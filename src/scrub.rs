//! Takes the user out of everything that goes into a bundle: the sandbox, project and
//! home directories in every spelling, then the user and computer name on their own.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::shorten::below_sandbox;
use crate::tree::{encodings, spellings};

const USER: &str = "user";
const COMPUTER: &str = "computer";

/// Names that many machines share. Replacing them would identify nobody better and
/// would damage ordinary text.
const GENERIC: [&str; 6] = ["root", USER, "admin", "administrator", COMPUTER, "localhost"];

/// In binary data, shorter names only count with their whole path.
const SHORTEST: usize = 2;

pub struct Scrubber {
    needles: Vec<Needle>,
    /// How the needles begin; most positions in a large file are none of these.
    first: HashSet<char>,
    fold: bool,
}

struct Needle {
    text: Vec<char>,
    put: &'static str,
    rule: Rule,
}

#[derive(Clone, Copy, PartialEq)]
enum Rule {
    /// The directory of the sandboxes; what is below it is shortened as well.
    Sandbox,
    /// A directory: not the beginning of a longer name.
    Directory,
    /// A name: only as a whole word.
    Word,
}

/// What this machine and user are called.
#[derive(Debug, Default)]
pub struct Identity {
    pub home: Vec<PathBuf>,
    pub users: Vec<String>,
    pub computers: Vec<String>,
}

impl Identity {
    pub fn of_this_machine() -> Self {
        let variable = |name: &str| std::env::var_os(name).map(|v| v.to_string_lossy().into_owned());
        let mut home: Vec<PathBuf> = std::env::home_dir().into_iter().collect();
        home.extend(["HOME", "USERPROFILE"].into_iter().filter_map(variable).map(PathBuf::from));
        home.retain(|dir| dir.components().count() > 1);
        // The system may know the directory by the target of a link.
        let real: Vec<PathBuf> = home.iter().filter_map(|dir| crate::sandbox::canonical(dir).ok()).collect();
        home.extend(real);

        let mut users: Vec<String> =
            ["USERNAME", "USER", "LOGNAME"].into_iter().filter_map(variable).collect();
        users.extend(home.iter().filter_map(|dir| Some(dir.file_name()?.to_string_lossy().into_owned())));
        let mut computers: Vec<String> =
            ["COMPUTERNAME", "HOSTNAME"].into_iter().filter_map(variable).collect();
        computers.extend(host_name());
        // `name.local` is also written as `name`.
        let short: Vec<String> =
            computers.iter().filter_map(|n| Some(n.split_once('.')?.0.to_owned())).collect();
        computers.extend(short);
        Identity { home, users, computers }
    }
}

#[cfg(unix)]
fn host_name() -> Option<String> {
    let mut buffer = [0_u8; 256];
    // SAFETY: the pointer and length describe `buffer`, which outlives the call.
    let failed = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    let name = buffer.split(|&b| b == 0).next()?;
    (failed == 0).then(|| String::from_utf8_lossy(name).into_owned())
}

#[cfg(not(unix))]
fn host_name() -> Option<String> {
    None // `COMPUTERNAME` is always set.
}

impl Scrubber {
    /// `sandboxes` holds all sandboxes, `project` is the tested directory.
    pub fn new(identity: &Identity, sandboxes: &Path, project: &Path) -> Self {
        let mut needles = Vec::new();
        let mut directory = |path: &Path, put, rule| {
            for mut text in spellings(path) {
                // macOS links `/var` and `/tmp` into `/private`.
                if let Some(short) = text.strip_prefix("/private/") {
                    needles.push(Needle::new(&format!("/{short}"), put, rule));
                }
                text.truncate(text.trim_end_matches(['/', '\\']).len());
                needles.push(Needle::new(&text, put, rule));
            }
        };
        directory(sandboxes, "<sandbox>", Rule::Sandbox);
        directory(project, "<project>", Rule::Directory);
        for home in &identity.home {
            directory(home, "~", Rule::Directory);
        }
        for (names, put) in [(&identity.users, USER), (&identity.computers, COMPUTER)] {
            for name in names {
                let generic = GENERIC.iter().any(|g| name.eq_ignore_ascii_case(g));
                if name.chars().count() < SHORTEST || generic {
                    continue;
                }
                let mut written = vec![name.clone()];
                written.extend(encodings(name));
                // Console output in an old code page turns into this.
                written.push(name.chars().map(|c| if c.is_ascii() { c } else { '\u{fffd}' }).collect());
                // Windows also writes `LONGNA~1` for a long name.
                if cfg!(windows) && (name.len() > 8 || name.contains(' ')) {
                    let start: String = name.chars().filter(|c| c.is_alphanumeric()).take(6).collect();
                    written.extend((1..=4).map(|n| format!("{start}~{n}")));
                }
                needles.extend(written.iter().map(|text| Needle::new(text, put, Rule::Word)));
            }
        }
        // The longest match wins.
        needles.sort_by(|a, b| b.text.len().cmp(&a.text.len()).then_with(|| a.text.cmp(&b.text)));
        needles.dedup_by(|a, b| a.text == b.text && a.rule == b.rule);
        needles.retain(|needle| !needle.text.is_empty());
        // macOS file names do not depend on case either.
        let fold = cfg!(any(windows, target_os = "macos"));
        let first = needles.iter().map(|needle| folded(needle.text[0], fold)).collect();
        Scrubber { needles, first, fold }
    }

    pub fn text(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        while let Some(next) = text[at..].chars().next() {
            let candidates: &[Needle] =
                if self.first.contains(&folded(next, self.fold)) { &self.needles } else { &[] };
            let found = candidates.iter().find_map(|needle| {
                let end = at + self.matches(&text[at..], &needle.text)?;
                let (before, after) = (&text[..at], text[end..].chars().next());
                let fits = match needle.rule {
                    Rule::Sandbox => true,
                    Rule::Directory => !after.is_some_and(|c| c.is_alphanumeric() || "-_".contains(c)),
                    Rule::Word => starts_word(before) && !after.is_some_and(char::is_alphanumeric),
                };
                fits.then_some((needle, end))
            });
            match found {
                Some((needle, end)) => {
                    out.push_str(needle.put);
                    at = match needle.rule {
                        Rule::Sandbox => text.len() - below_sandbox(&text[end..]).len(),
                        _ => end,
                    };
                }
                None => {
                    out.push(next);
                    at += next.len_utf8();
                }
            }
        }
        out
    }

    /// The length in bytes of `needle` at the start of `text`.
    fn matches(&self, text: &str, needle: &[char]) -> Option<usize> {
        let same = |a: char, b: char| a == b || (self.fold && a.to_lowercase().eq(b.to_lowercase()));
        let mut chars = text.chars();
        let mut length = 0;
        for &wanted in needle {
            let found = chars.next().filter(|&c| same(c, wanted))?;
            length += found.len_utf8();
        }
        Some(length)
    }

    /// Does data that cannot be rewritten mention a name or a personal directory?
    pub fn found_in(&self, data: &[u8]) -> bool {
        let lower = |mut bytes: Vec<u8>| {
            if self.fold {
                bytes.make_ascii_lowercase();
            }
            bytes
        };
        let mut wanted = Vec::new();
        for needle in &self.needles {
            let text: String = needle.text.iter().collect();
            for text in [text.to_lowercase(), text.to_uppercase(), text] {
                wanted.push(lower(text.encode_utf16().flat_map(u16::to_le_bytes).collect()));
                wanted.push(lower(text.encode_utf16().flat_map(u16::to_be_bytes).collect()));
                if text.chars().all(|c| u32::from(c) < 256) {
                    wanted.push(lower(text.chars().map(|c| u32::from(c) as u8).collect()));
                }
                wanted.push(lower(text.into_bytes()));
            }
        }
        wanted.sort();
        wanted.dedup();
        let data = lower(data.to_vec());
        let mut first: [Vec<&[u8]>; 256] = std::array::from_fn(|_| Vec::new());
        for needle in &wanted {
            first[usize::from(needle[0])].push(needle);
        }
        (0..data.len()).any(|at| first[usize::from(data[at])].iter().any(|n| data[at..].starts_with(n)))
    }
}

impl Needle {
    fn new(text: &str, put: &'static str, rule: Rule) -> Self {
        Needle { text: text.chars().collect(), put, rule }
    }
}

fn folded(c: char, fold: bool) -> char {
    if fold { c.to_lowercase().next().unwrap_or(c) } else { c }
}

/// Is a word that follows `before` a word of its own? Escape sequences end in letters
/// and digits but do not belong to it: `\n`, `%2F`, `\u005c` and terminal colours.
fn starts_word(before: &str) -> bool {
    if !before.chars().next_back().is_some_and(char::is_alphanumeric) {
        return true;
    }
    let tail: Vec<char> = before.chars().rev().take(8).collect();
    let hex = |range: std::ops::Range<usize>| {
        tail.get(range).is_some_and(|t| t.iter().all(char::is_ascii_hexdigit))
    };
    let escaped = matches!(tail.get(..2), Some(['n' | 't' | 'r', '\\']))
        || (hex(0..2) && tail.get(2) == Some(&'%'))
        || (hex(0..4) && matches!(tail.get(4..6), Some(['u', '\\'])));
    // `ESC [ 1 ; 32 m`
    let colour = before.strip_suffix('m').is_some_and(|rest| {
        rest.trim_end_matches(|c: char| c.is_ascii_digit() || c == ';').ends_with("\u{1b}[")
    });
    escaped || colour
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scrubber(user: &str) -> Scrubber {
        let base = PathBuf::from(if cfg!(windows) { r"C:\Users" } else { "/home" });
        let identity = Identity {
            home: vec![base.join(user)],
            users: vec![user.to_owned()],
            computers: vec!["TOWER-7".to_owned()],
        };
        Scrubber::new(&identity, &base.join(user).join("tmp").join("cd-1"), &base.join(user).join("app"))
    }

    #[test]
    fn a_name_is_replaced_only_as_a_whole_word() {
        let scrub = scrubber("zora");
        assert_eq!(scrub.text("zora, zora_2 (zora@TOWER-7)"), "user, user_2 (user@computer)");
        assert_eq!(scrub.text("zorah amazora zora9"), "zorah amazora zora9");
        assert_eq!(scrub.text(r"a\nzora %2Fzora \u005czora"), r"a\nuser %2Fuser \u005cuser");
        assert_eq!(scrub.text("\u{1b}[1;32mzora\u{1b}[0m"), "\u{1b}[1;32muser\u{1b}[0m");
    }

    #[test]
    #[cfg(unix)]
    fn directories_are_shortened() {
        let scrub = scrubber("zora");
        assert_eq!(scrub.text("/home/zora/tmp/cd-1/t0003/w/app/x"), "<sandbox>/app/x");
        assert_eq!(scrub.text("/home/zora/app/src and /home/zora/other"), "<project>/src and ~/other");
        assert_eq!(scrub.text("/home/zora-b"), "/home/user-b");
    }

    #[test]
    #[cfg(windows)]
    fn directories_are_shortened() {
        let scrub = scrubber("Zora Quill");
        assert_eq!(scrub.text(r"c:\users\ZORA QUILL\tmp\cd-1\t0003\w\app"), r"<sandbox>\app");
        assert_eq!(scrub.text("file:///C:/Users/Zora%20Quill/app/a"), "file:///<project>/a");
        assert_eq!(
            scrub.text(r#"{"p":"C:\\Users\\Zora Quill\\x"} /c/Users/Zora Quill"#),
            r#"{"p":"~\\x"} ~"#
        );
        assert_eq!(scrub.text(r"D:\ZORAQU~1\y"), r"D:\user\y");
    }

    #[test]
    fn generic_names_stay() {
        assert_eq!(scrubber("root").text("the root of it"), "the root of it");
    }

    #[test]
    fn binary_data_is_searched_in_both_encodings() {
        let scrub = scrubber("zora");
        let wide: Vec<u8> = "..zora..".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(scrub.found_in(b"\0\x01zora\0"));
        assert!(scrub.found_in(&wide));
        assert!(!scrub.found_in(b"\0\x01zo\0ra"));
    }
}
