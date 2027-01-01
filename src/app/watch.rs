//! Which files an app changes, and noticing that while it happens.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::facts;
use super::place::Place;
use super::ready::{Stamp, stamp};

/// Looking at every file of a large app would take longer than the writes to catch.
const WATCHED: usize = 48;

/// When every file of a place was last changed.
#[derive(Debug)]
pub struct Snapshot(BTreeMap<PathBuf, Stamp>, [PathBuf; 2]);

impl Snapshot {
    pub fn take(place: &Place) -> Self {
        let mut files = BTreeMap::new();
        for root in [&place.work, &place.home] {
            facts::walk(root, &mut |path| {
                files.insert(path.to_owned(), stamp(path));
            });
        }
        Snapshot(files, [place.work.clone(), place.home.clone()])
    }

    /// The files that are new, different or gone in `later`. Caches and the like are left out,
    /// since nobody would miss them.
    pub fn changes(&self, later: &Snapshot) -> Vec<PathBuf> {
        let inside =
            |path: &Path| later.1.iter().find_map(|root| path.strip_prefix(root).ok().map(Path::to_owned));
        let changed = later.0.iter().filter(|(path, stamp)| self.0.get(*path) != Some(stamp));
        let gone = self.0.keys().filter(|path| !later.0.contains_key(*path));
        let mut paths: Vec<PathBuf> = changed
            .map(|(path, _)| path)
            .chain(gone)
            .filter(|path| inside(path).is_some_and(|name| !facts::is_disposable(&name)))
            .cloned()
            .collect();
        let step = paths.len().div_ceil(WATCHED).max(1);
        paths.sort();
        paths.into_iter().step_by(step).collect()
    }
}

/// Counts the changes to some files from now on.
#[derive(Debug)]
pub struct Watch {
    pending: Vec<(PathBuf, Stamp)>,
    changed: usize,
}

impl Watch {
    pub fn new(files: &[PathBuf]) -> Self {
        let with_stamp = |path: &PathBuf| (path.clone(), stamp(path));
        Watch { pending: files.iter().map(with_stamp).collect(), changed: 0 }
    }

    /// How many of the files have changed.
    pub fn changed(&mut self) -> usize {
        let before = self.pending.len();
        self.pending.retain(|(path, known)| stamp(path) == *known);
        self.changed += before - self.pending.len();
        self.changed
    }
}

/// `path` below one of the two directories of the app, as shown to the user.
pub fn shown(place: &Place, path: &Path) -> String {
    let below = |root: &Path, prefix: &str| {
        path.strip_prefix(root)
            .ok()
            .map(|rest| prefix.to_owned() + &rest.to_string_lossy().replace('\\', "/"))
    };
    below(&place.home, "~/").or_else(|| below(&place.work, "")).unwrap_or_else(|| path.display().to_string())
}
