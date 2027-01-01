//! Snapshots of a directory and the differences between them.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::hash::Hasher;
use std::io::Read;
use std::path::Path;

use crate::error::{Error, Result};
use crate::glob;
use crate::sandbox::Sandbox;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Dir,
    File {
        len: u64,
        hash: u64,
    },
    /// The target, with the path of the sandbox replaced.
    Link(String),
    /// Exists but cannot be read.
    Unreadable,
}

/// Relative `/`-separated path to entry. Modification times are not recorded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree {
    pub entries: BTreeMap<String, Entry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The file holds only the first `have` of `want` bytes.
    Truncated { have: u64, want: u64 },
    /// The content differs in some other way.
    Content { have: u64, want: u64 },
    /// A file became a directory, a link changed its target, and so on.
    Kind,
}

/// What a run left behind compared with what it should have left behind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Diff {
    pub missing: Vec<String>,
    pub extra: Vec<String>,
    pub changed: Vec<(String, Change)>,
}

impl Tree {
    pub fn read(sandbox: &Sandbox, ignore: &[String]) -> Result<Tree> {
        let mut tree = Tree::default();
        let normaliser = Normaliser::new(sandbox);
        tree.walk(&sandbox.work, "", ignore, &normaliser)?;
        Ok(tree)
    }

    fn walk(&mut self, dir: &Path, relative: &str, ignore: &[String], norm: &Normaliser) -> Result<()> {
        for entry in fs::read_dir(dir).map_err(|e| Error::io("read", dir, &e))? {
            // Files can vanish while a detached grandchild is still cleaning up.
            let Ok(entry) = entry else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let inside = if relative.is_empty() { name } else { format!("{relative}/{name}") };
            if ignore.iter().any(|p| glob::covers(p, &inside)) {
                continue;
            }
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            let found = if kind.is_dir() {
                match self.walk(&path, &inside, ignore, norm) {
                    Ok(()) => Entry::Dir,
                    Err(_) => Entry::Unreadable,
                }
            } else if kind.is_symlink() {
                fs::read_link(&path).map_or(Entry::Unreadable, |target| {
                    let target = norm.apply(target.to_string_lossy().as_bytes());
                    Entry::Link(String::from_utf8_lossy(&target).into_owned())
                })
            } else if kind.is_file() {
                fingerprint(&path, norm).unwrap_or(Entry::Unreadable)
            } else {
                Entry::Unreadable
            };
            self.entries.insert(inside, found);
        }
        Ok(())
    }

    /// Paths that are new or different in `self` compared with `before`.
    pub fn changed_since(&self, before: &Tree) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(path, entry)| before.entries.get(*path) != Some(entry))
            .map(|(path, _)| path.clone())
            .collect()
    }

    /// Compares `self`, found in `sandbox`, with `want`, whose files are in `reference`.
    pub fn diff(&self, sandbox: &Sandbox, want: &Tree, reference: &Sandbox, skip: &BTreeSet<String>) -> Diff {
        let mut diff = Diff::default();
        for (path, wanted) in &want.entries {
            if skip.contains(path) {
                continue;
            }
            match self.entries.get(path) {
                None => diff.missing.push(path.clone()),
                Some(found) if found == wanted => {}
                Some(Entry::File { len: have, .. }) if matches!(wanted, Entry::File { .. }) => {
                    let Entry::File { len: want, .. } = wanted else { continue };
                    let torn = have < want
                        && is_prefix(
                            &sandbox.work.join(path),
                            &Normaliser::new(sandbox),
                            &reference.work.join(path),
                            &Normaliser::new(reference),
                        );
                    let change = if torn {
                        Change::Truncated { have: *have, want: *want }
                    } else {
                        Change::Content { have: *have, want: *want }
                    };
                    diff.changed.push((path.clone(), change));
                }
                Some(_) => diff.changed.push((path.clone(), Change::Kind)),
            }
        }
        for path in self.entries.keys() {
            if !want.entries.contains_key(path) && !skip.contains(path) {
                diff.extra.push(path.clone());
            }
        }
        diff
    }
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.missing.is_empty() && self.extra.is_empty() && self.changed.is_empty()
    }

    /// Nothing missing or altered; leftover files are allowed.
    pub fn only_extra(&self) -> bool {
        self.missing.is_empty() && self.changed.is_empty()
    }

    pub fn truncated(&self) -> impl Iterator<Item = &str> {
        self.changed
            .iter()
            .filter(|(_, change)| matches!(change, Change::Truncated { .. }))
            .map(|(path, _)| path.as_str())
    }

    /// One line per difference, the worst first.
    pub fn lines(&self) -> Vec<String> {
        let changed = self.changed.iter().map(|(path, change)| match change {
            Change::Truncated { have: 0, want } => format!("{path}: empty instead of {want} bytes long"),
            Change::Truncated { have, want } => format!("{path}: cut off after {have} of {want} bytes"),
            Change::Content { have, want } if have == want => {
                format!("{path}: different content, same size ({have} bytes)")
            }
            Change::Content { have, want } => {
                format!("{path}: different content ({have} bytes, expected {want})")
            }
            Change::Kind => format!("{path}: different kind of file"),
        });
        let missing = self.missing.iter().map(|path| format!("{path}: missing"));
        let extra = self.extra.iter().map(|path| format!("{path}: left over"));
        changed.chain(missing).chain(extra).collect()
    }

    /// The first difference and how many more there are, for one-line summaries.
    pub fn headline(&self) -> Option<String> {
        let lines = self.lines();
        let first = lines.first()?;
        Some(match lines.len() {
            1 => first.clone(),
            n => format!("{first} (+{} more)", n - 1),
        })
    }
}

/// Replaces the sandbox's own path in file content and output, because it is different
/// in every run and would make identical results look different.
#[derive(Debug, Clone)]
pub struct Normaliser {
    needles: Vec<Vec<u8>>,
    /// Can a needle begin with this byte?
    first: [bool; 256],
}

impl Normaliser {
    pub fn new(sandbox: &Sandbox) -> Self {
        let spellings: Vec<String> =
            [&sandbox.work, &sandbox.outer].into_iter().flat_map(|path| spellings(path)).collect();
        let mut needles: Vec<Vec<u8>> = spellings.into_iter().map(String::into_bytes).collect();
        // The longest match wins; sorting by content as well brings equal ones together.
        needles.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        needles.dedup();
        let mut first = [false; 256];
        for needle in &needles {
            first[usize::from(needle[0])] = true;
        }
        Normaliser { needles, first }
    }

    pub fn apply(&self, content: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(content.len());
        self.append(content, content.len(), &mut out);
        out
    }

    /// Handles everything that begins before `end` and returns where it stopped, which is
    /// behind `end` if a path reached over it.
    fn append(&self, content: &[u8], end: usize, out: &mut Vec<u8>) -> usize {
        let mut at = 0;
        while at < end {
            let found = if self.first[usize::from(content[at])] {
                self.needles.iter().find(|needle| content[at..].starts_with(needle))
            } else {
                None
            };
            match found {
                Some(needle) => {
                    out.extend_from_slice(b"<sandbox>");
                    at += needle.len();
                }
                None => {
                    out.push(content[at]);
                    at += 1;
                }
            }
        }
        at
    }
}

/// Every way a program may write this path.
pub(crate) fn spellings(path: &Path) -> Vec<String> {
    let native = path.to_string_lossy().into_owned();
    let mut spellings = Vec::new();
    if cfg!(windows) {
        let forward = native.replace('\\', "/");
        spellings.push(native.replace('\\', r"\\"));
        if let Some((drive, rest)) = forward.split_once(':') {
            // The spelling used by Git Bash and other MSYS programs.
            spellings.push(format!("/{}{rest}", drive.to_lowercase()));
        }
        spellings.push(forward);
    }
    spellings.push(native);
    // As in `file:` addresses and JSON files.
    let encoded: Vec<String> = spellings.iter().flat_map(|text| encodings(text)).collect();
    spellings.extend(encoded);
    spellings
}

/// Percent-encoded and JSON-escaped.
pub(crate) fn encodings(text: &str) -> [String; 3] {
    [percent(text, ""), percent(text, "!'()*"), unicode_escapes(text)]
}

/// `C:/a b` as `C:/a%20b`. Programs disagree about some characters, which stay if they
/// are in `keep`.
fn percent(text: &str, keep: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        let c = char::from(byte);
        if c.is_ascii_alphanumeric() || "-_.~/:\\".contains(c) || (c.is_ascii() && keep.contains(c)) {
            out.push(c);
        } else {
            out += &format!("%{byte:02X}");
        }
    }
    out
}

/// `ü` as `\u00fc`.
fn unicode_escapes(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            out.extend(c.encode_utf16(&mut [0; 2]).iter().map(|unit| format!("\\u{unit:04x}")));
        }
    }
    out
}

/// Reads in pieces, since files can be large.
fn fingerprint(path: &Path, norm: &Normaliser) -> std::io::Result<Entry> {
    let mut file = File::open(path)?;
    let mut hasher = std::hash::DefaultHasher::new();
    let mut len = 0;
    let longest = norm.needles.first().map_or(0, Vec::len);
    let (mut content, mut out) = (Vec::new(), Vec::new());
    loop {
        let read = Read::by_ref(&mut file).take(1 << 20).read_to_end(&mut content)?;
        // A path may be cut in two here, so its possible beginning waits for the rest.
        let end = if read == 0 { content.len() } else { content.len().saturating_sub(longest) };
        let done = norm.append(&content, end, &mut out);
        content.drain(..done);
        hasher.write(&out);
        len += out.len() as u64;
        out.clear();
        if read == 0 {
            return Ok(Entry::File { len, hash: hasher.finish() });
        }
    }
}

/// Is the file at `part` a strict beginning of the file at `whole`?
fn is_prefix(part: &Path, part_norm: &Normaliser, whole: &Path, whole_norm: &Normaliser) -> bool {
    let (Ok(part), Ok(whole)) = (fs::read(part), fs::read(whole)) else {
        return false;
    };
    whole_norm.apply(&whole).starts_with(&part_norm.apply(&part))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn differences_are_told_worst_first() {
        let diff = Diff {
            missing: vec!["b".into()],
            extra: vec!["c".into()],
            changed: vec![
                ("a".into(), Change::Truncated { have: 0, want: 9 }),
                ("d".into(), Change::Truncated { have: 4, want: 9 }),
            ],
        };
        assert_eq!(
            diff.lines(),
            [
                "a: empty instead of 9 bytes long",
                "d: cut off after 4 of 9 bytes",
                "b: missing",
                "c: left over"
            ]
        );
        assert_eq!(diff.headline().unwrap(), "a: empty instead of 9 bytes long (+3 more)");
        assert_eq!(Diff::default().headline(), None);
    }

    #[test]
    fn every_spelling_of_the_sandbox_path_is_normalised() {
        let outer = PathBuf::from(if cfg!(windows) { r"C:\t\t0001" } else { "/t/t0001" });
        let sandbox = Sandbox { work: outer.join("w").join("x"), tmp: outer.join("tmp"), outer };
        let native = sandbox.work.join("a").display().to_string();
        let normaliser = Normaliser::new(&sandbox);
        let mut spellings = vec![native.clone()];
        if cfg!(windows) {
            spellings.push(native.replace('\\', "/"));
            spellings.push(native.replace('\\', r"\\"));
            spellings.push("/c/t/t0001/w/x/a".to_owned());
        }
        for spelling in spellings {
            let text = String::from_utf8(normaliser.apply(format!("in {spelling}!").as_bytes())).unwrap();
            assert!(text.starts_with("in <sandbox>") && text.ends_with("a!"), "{spelling}: {text}");
        }
        assert_eq!(normaliser.apply(b"/unrelated C:\\x"), b"/unrelated C:\\x");
    }

    #[test]
    fn encoded_paths_are_normalised_too() {
        let outer = PathBuf::from(if cfg!(windows) { r"C:\t\t0001" } else { "/t/t0001" });
        let work = outer.join("w").join("my (1)").join("ü");
        let sandbox = Sandbox { work, tmp: outer.join("tmp"), outer };
        let normaliser = Normaliser::new(&sandbox);
        let start = if cfg!(windows) { "C:/t/t0001/w" } else { "/t/t0001/w" };
        for rest in ["/my%20(1)/%C3%BC", "/my%20%281%29/%C3%BC", r"/my (1)/\u00fc"] {
            let text = normaliser.apply(format!("file:///{start}{rest}/a").as_bytes());
            assert_eq!(String::from_utf8(text).unwrap(), "file:///<sandbox>/a", "{rest}");
        }
    }

    #[test]
    fn large_files_are_normalised_across_the_pieces() {
        let base = std::env::temp_dir().join(format!("crashdummy-tree-{}", std::process::id()));
        let entry = |name: &str| {
            let outer = base.join(name);
            let sandbox = Sandbox { work: outer.join("w"), tmp: outer.join("tmp"), outer };
            fs::create_dir_all(&sandbox.work).unwrap();
            let line = format!("{}\n", sandbox.work.display());
            fs::write(sandbox.work.join("big"), line.repeat(40_000)).unwrap();
            Tree::read(&sandbox, &[]).unwrap()
        };
        let (short, long) = (entry("a"), entry("a-much-longer-name"));
        fs::remove_dir_all(&base).unwrap();
        assert_eq!(short, long);
    }
}
