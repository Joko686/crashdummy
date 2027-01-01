//! What the files of an app say, to find out whether something was lost.
//!
//! Apps rewrite their files all the time, with new time stamps and in another order, so
//! comparing bytes would raise false alarms. Instead every file is split into facts, such as
//! `theme = dark`. Those that are the same after every normal run are expected to be there
//! after a crash as well.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_json::Value;

use super::place::Place;
use super::watch::shown;
use crate::crash::printable;
use crate::glob;

/// Larger files are only checked for being there, and for what they begin with.
const LARGEST: u64 = 8_000_000;

/// A setting and its value, or a line that has no such form and an empty value.
type Fact = (String, String);

#[derive(Debug, Clone, Default)]
pub struct Facts(BTreeMap<String, File>);

#[derive(Debug, Clone)]
struct File {
    kind: Kind,
    size: u64,
    /// The first bytes, by which binary formats are recognised.
    start: Vec<u8>,
    facts: BTreeSet<Fact>,
    /// The content if it is text, to recognise a part of it.
    text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Json,
    Text,
    Binary,
}

/// What is the same after every normal run.
#[derive(Debug)]
pub struct Expected {
    files: BTreeMap<String, File>,
    /// Facts that a new user does not have, by file. Everything else may be a default.
    own: BTreeMap<String, BTreeSet<Fact>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Damage {
    /// As shown to the user: `~/` is the home directory of the test.
    pub path: String,
    pub what: String,
    /// Most of the file is lost, or something that the user had set.
    pub serious: bool,
}

/// Visits every file below `dir`, without following links.
pub fn walk(dir: &Path, visit: &mut dyn FnMut(&Path)) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => walk(&entry.path(), visit),
            Ok(kind) if kind.is_file() => visit(&entry.path()),
            _ => {}
        }
    }
}

/// Files that an app may lose at any time, judged by the names on the way to them.
pub fn is_disposable(path: &Path) -> bool {
    const WORDS: &[&str] = &["cache", "crash", "backup", "telemetry", "thumbnail"];
    const NAMES: &[&str] =
        &["log", "logs", "temp", "tmp", "lock", "lockfile", "pid", "__pycache__", "webkit"];
    const ENDINGS: &[&str] =
        &["log", "tmp", "temp", "lock", "lck", "pid", "bak", "old", "pyc", "dmp", "journal", "wal", "shm"];
    path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy().to_lowercase();
        WORDS.iter().any(|word| name.contains(word)) || NAMES.contains(&name.as_str())
    }) || path.file_name().map(|name| name.to_string_lossy().to_lowercase()).is_some_and(|name| {
        // `x.db-journal` and `app.log.1` as well.
        name.ends_with('~') || name.split(['.', '-']).skip(1).any(|part| ENDINGS.contains(&part))
    })
}

impl Facts {
    pub fn read(place: &Place, ignore: &[String]) -> Self {
        let mut files = BTreeMap::new();
        for root in [&place.work, &place.home] {
            walk(root, &mut |path| {
                let inside = path.strip_prefix(root).unwrap_or(path);
                let name = inside.to_string_lossy().replace('\\', "/");
                if is_disposable(inside) || ignore.iter().any(|pattern| glob::covers(pattern, &name)) {
                    return;
                }
                if let Some(file) = File::read(path) {
                    files.insert(shown(place, path), file);
                }
            });
        }
        Facts(files)
    }
}

impl File {
    fn read(path: &Path) -> Option<File> {
        use std::io::Read;
        let size = fs::metadata(path).ok()?.len();
        let mut data = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(if size > LARGEST { 64 } else { LARGEST })
            .read_to_end(&mut data)
            .ok()?;
        Some(File::parse(size, data))
    }

    fn parse(size: u64, data: Vec<u8>) -> File {
        let start = data[..data.len().min(8)].to_vec();
        let binary = |start| File { kind: Kind::Binary, size, start, facts: BTreeSet::new(), text: None };
        if size > LARGEST || data.contains(&0) && !data.starts_with(&[0xFF, 0xFE]) {
            return binary(start);
        }
        let text = match data.strip_prefix(&[0xFF, 0xFE]) {
            // What Windows calls Unicode.
            Some(wide) => String::from_utf16(
                &wide.as_chunks().0.iter().map(|&pair| u16::from_le_bytes(pair)).collect::<Vec<_>>(),
            )
            .ok(),
            None => String::from_utf8(data).ok(),
        };
        let Some(text) = text else { return binary(start) };
        let mut facts = BTreeSet::new();
        let kind = match serde_json::from_str::<Value>(&text) {
            Ok(value) if value.is_object() || value.is_array() => {
                leaves(&value, String::new(), &mut facts);
                Kind::Json
            }
            _ => {
                facts.extend(text.lines().map(str::trim).filter(|line| !line.is_empty()).map(split));
                Kind::Text
            }
        };
        File { kind, size, start, facts, text: Some(text) }
    }
}

fn leaves(value: &Value, path: String, facts: &mut BTreeSet<Fact>) {
    match value {
        Value::Object(map) if !map.is_empty() => {
            for (key, value) in map {
                leaves(value, if path.is_empty() { key.clone() } else { format!("{path}.{key}") }, facts);
            }
        }
        // Without the position, which changes as soon as something is added.
        Value::Array(items) if !items.is_empty() => {
            items.iter().for_each(|item| leaves(item, format!("{path}[]"), facts));
        }
        Value::String(text) => {
            facts.insert((path, text.clone()));
        }
        other => {
            facts.insert((path, other.to_string()));
        }
    }
}

/// `width = 300`, `name: x`, or any other line.
fn split(line: &str) -> Fact {
    match line.split_once(['=', ':']) {
        Some((key, value)) => (key.trim().to_owned(), value.trim().trim_matches(['"', ',']).to_owned()),
        None => (line.to_owned(), String::new()),
    }
}

/// Numbers and switches describe the state of an app, for example how often it has crashed.
fn is_state(value: &str) -> bool {
    matches!(value, "true" | "false" | "null" | "yes" | "no") || value.parse::<f64>().is_ok()
}

impl Expected {
    /// `runs` are the facts after each normal run, `new` those of an app that nobody has used.
    pub fn new(runs: &[Facts], new: Option<&Facts>) -> Self {
        let mut files = BTreeMap::new();
        if let [first, others @ ..] = runs {
            'files: for (path, file) in &first.0 {
                let mut common = file.clone();
                for other in others {
                    let Some(other) = other.0.get(path).filter(|other| other.kind == file.kind) else {
                        continue 'files;
                    };
                    common.facts.retain(|fact| other.facts.contains(fact));
                    common.size = common.size.min(other.size);
                    let same = common.start.iter().zip(&other.start).take_while(|(a, b)| a == b).count();
                    common.start.truncate(same);
                }
                files.insert(path.clone(), common);
            }
        }
        let own = match new {
            None => BTreeMap::new(),
            Some(new) => files
                .iter()
                .map(|(path, file)| {
                    let default = new.0.get(path).map(|file| &file.facts);
                    let own = file.facts.iter().filter(|fact| !default.is_some_and(|d| d.contains(*fact)));
                    (path.clone(), own.cloned().collect())
                })
                .collect(),
        };
        Expected { files, own }
    }

    pub fn is_empty(&self) -> bool {
        self.files.values().all(|file| file.size == 0)
    }

    /// `3 files with 41 entries`
    pub fn text(&self) -> String {
        let (files, facts) =
            (self.files.len(), self.files.values().map(|file| file.facts.len()).sum::<usize>());
        let files = if files == 1 { "1 file".to_owned() } else { format!("{files} files") };
        match facts {
            0 => files,
            1 => format!("{files} with 1 entry"),
            n => format!("{files} with {n} entries"),
        }
    }

    /// What is worse than after a normal run.
    pub fn damages(&self, found: &Facts) -> Vec<Damage> {
        let damage = |path: &String, (what, serious)| Damage { path: path.clone(), what, serious };
        self.files
            .iter()
            .filter_map(|(path, file)| {
                let own = self.own.get(path);
                Some(damage(path, compare(file, own, found.0.get(path))?))
            })
            .collect()
    }
}

fn compare(wanted: &File, own: Option<&BTreeSet<Fact>>, found: Option<&File>) -> Option<(String, bool)> {
    let serious = |what: String| Some((what, true));
    let Some(found) = found else { return serious("is gone".to_owned()) };
    if wanted.size == 0 {
        return None;
    }
    if found.size == 0 {
        return serious(format!("is empty instead of about {} bytes long", wanted.size));
    }
    if wanted.start.len() >= 4 && wanted.kind == Kind::Binary && !found.start.starts_with(&wanted.start) {
        return serious("does not begin like a file of this kind any more".to_owned());
    }
    if let (Some(all), Some(part)) = (&wanted.text, &found.text)
        && part.len() < all.len()
        && all.starts_with(part.as_str())
    {
        return serious(format!("is cut off after {} of {} bytes", part.len(), all.len()));
    }
    if wanted.kind == Kind::Json && found.kind != Kind::Json {
        return serious("is not valid JSON any more".to_owned());
    }
    let is_lost = |fact: &&Fact| {
        let (key, value) = fact;
        // Another number or switch in the same place is a change of state, not a loss.
        let still_state = is_state(value) && found.facts.iter().any(|(k, v)| k == key && is_state(v));
        !found.facts.contains(*fact) && !still_state
    };
    let lost: Vec<&Fact> = wanted.facts.iter().filter(is_lost).collect();
    let lost_own: Vec<&Fact> = own.into_iter().flatten().filter(is_lost).collect();
    let most = |lost: &[&Fact], all: usize| lost.len() * 2 > all;
    // Its own settings are what a user would notice, so name one of those if possible.
    let example = lost_own.first().or(lost.first())?;
    let example = match example {
        (key, value) if value.is_empty() => printable(key, 60),
        (key, value) => format!("{} = {}", printable(key, 40), printable(value, 40)),
    };
    let is_serious = most(&lost, wanted.facts.len())
        || own.is_some_and(|own| most(&lost_own, own.len()) && !own.is_empty());
    Some((format!("lost {} of {} entries, e.g. {example}", lost.len(), wanted.facts.len()), is_serious))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(files: &[(&str, &str)]) -> Facts {
        let file = |&(path, text): &(&str, &str)| {
            (path.to_owned(), File::parse(text.len() as u64, text.as_bytes().to_vec()))
        };
        Facts(files.iter().map(file).collect())
    }

    fn compare(normal: &[&str], new: Option<&str>, found: &str) -> Option<(String, bool)> {
        let runs: Vec<Facts> = normal.iter().map(|text| facts(&[("~/a", text)])).collect();
        let new = new.map(|text| facts(&[("~/a", text)]));
        let damages = Expected::new(&runs, new.as_ref()).damages(&facts(&[("~/a", found)]));
        damages.into_iter().next().map(|damage| (damage.what, damage.serious))
    }

    const SETTINGS: &str = r#"{"theme":"dark","font":"Mono","size":12,"open":["a.txt","b.txt"]}"#;

    #[test]
    fn harmless_differences_are_no_damage() {
        // Another order, another number, something new.
        let found =
            r#"{"size":13,"font":"Mono","theme":"dark","open":["c.txt","b.txt","a.txt"],"crashed":true}"#;
        assert_eq!(compare(&[SETTINGS], None, found), None);
        // What changes in normal runs as well is not expected.
        let runs = ["time=10:00\nname=x\n", "time=10:05\nname=x\n"];
        assert_eq!(compare(&runs, None, "time=11:00\nname=x\n"), None);
    }

    #[test]
    fn files_that_are_gone_empty_cut_off_or_broken_are_damaged() {
        let what = |found: &str| compare(&[SETTINGS], None, found).unwrap();
        assert!(what("").0.starts_with("is empty"));
        assert!(what(&SETTINGS[..30]).0.starts_with("is cut off after 30"));
        assert_eq!(what(&format!("{SETTINGS}]")), ("is not valid JSON any more".to_owned(), true));
        let gone = Expected::new(&[facts(&[("~/a", "x")])], None).damages(&facts(&[]));
        assert_eq!(gone[0].what, "is gone");
    }

    #[test]
    fn losing_most_entries_is_serious_and_losing_one_is_not() {
        let found = r#"{"theme":"light","font":"Mono","size":12,"open":["a.txt","b.txt"]}"#;
        let (what, serious) = compare(&[SETTINGS], None, found).unwrap();
        assert_eq!((what.as_str(), serious), ("lost 1 of 5 entries, e.g. theme = dark", false));
        assert!(compare(&[SETTINGS], None, r#"{"theme":"light"}"#).unwrap().1);
    }

    #[test]
    fn what_the_user_has_set_counts_more_than_defaults() {
        let (new, used) = ("a=x\nb=x\nc=x\nname=nobody", "a=x\nb=x\nc=x\nname=somebody");
        assert_eq!(
            compare(&[used], None, new).unwrap(),
            ("lost 1 of 4 entries, e.g. name = somebody".into(), false)
        );
        assert!(compare(&[used], Some(new), new).unwrap().1);
    }

    #[test]
    fn disposable_files_are_known_by_their_names() {
        for path in ["Cache/x", "x.log", "app.log.1", "a.db-journal", "tmp/x", "GPUCache/index", "x.ini~"] {
            assert!(is_disposable(Path::new(path)), "{path}");
        }
        for path in ["settings.json", "login.db", "catalog/x.xml", "template.ini", "a-b.cfg"] {
            assert!(!is_disposable(Path::new(path)), "{path}");
        }
    }
}
