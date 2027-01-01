//! `--data`: real settings of the user, as a copy.
//!
//! The copy goes to the same place in the home directory of the test, where the app looks for
//! it. The original is only read, and at the end it has to be exactly as it was.

use std::collections::BTreeMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::glob;
use crate::interrupt;
use crate::options::Options;
use crate::sandbox::{self, canonical};

/// What the original looked like when it was copied.
#[derive(Debug)]
pub struct Original {
    path: PathBuf,
    files: BTreeMap<PathBuf, u64>,
    exclude: Vec<String>,
}

/// Where the user's directories are, and where the same ones are in every home directory.
fn homes() -> Vec<(PathBuf, &'static str)> {
    let known: &[(&str, &str)] = if cfg!(windows) {
        &[("APPDATA", r"AppData\Roaming"), ("LOCALAPPDATA", r"AppData\Local")]
    } else {
        &[
            ("XDG_CONFIG_HOME", ".config"),
            ("XDG_DATA_HOME", ".local/share"),
            ("XDG_STATE_HOME", ".local/state"),
        ]
    };
    let known =
        known.iter().filter_map(|&(name, place)| Some((PathBuf::from(std::env::var_os(name)?), place)));
    known
        .chain(std::env::home_dir().map(|home| (home, "")))
        .filter_map(|(dir, place)| Some((canonical(&dir).ok()?, place)))
        .filter(|(dir, _)| dir.components().count() > 1)
        .collect()
}

/// Copies `path` into the home directory of the test.
pub fn bring(path: &Path, home: &Path, options: &Options, notes: &mut Vec<String>) -> Result<Original> {
    let real = canonical(path)?;
    let place = homes().into_iter().find_map(|(dir, place)| {
        let inside = real.strip_prefix(&dir).ok()?;
        (!inside.as_os_str().is_empty()).then(|| home.join(place).join(inside))
    });
    let Some(to) = place else {
        return Err(Error::msg(format!(
            "--data {} is not in your home directory, so the app would not find the copy in the one of the test",
            path.display()
        )));
    };
    let original = Original {
        files: fingerprint(&real, &options.exclude)?,
        path: real,
        exclude: options.exclude.clone(),
    };
    let parent = to.parent().unwrap_or(home);
    fs::create_dir_all(parent).map_err(|e| Error::io("create", parent, &e))?;
    if original.path.is_dir() {
        fs::create_dir_all(&to).map_err(|e| Error::io("create", &to, &e))?;
        notes.extend(sandbox::copy_directory(&original.path, &to, options)?);
    } else {
        fs::copy(&original.path, &to).map_err(|e| Error::io("copy", path, &e))?;
    }
    Ok(original)
}

impl Original {
    /// `Err` if anything in it is not as it was.
    pub fn check(&self) -> Result<()> {
        let now = fingerprint(&self.path, &self.exclude)?;
        let before =
            self.files.iter().filter(|(path, hash)| now.get(*path) != Some(hash)).map(|(path, _)| path);
        let Some(changed) = before.chain(now.keys().filter(|path| !self.files.contains_key(*path))).next()
        else {
            return Ok(());
        };
        Err(Error::msg(format!(
            "stopped, because {} has changed during the test\n\
             the tested app cannot write there, so it was another program, perhaps the app itself, if it is \
             open; close it, or leave the file out with --exclude",
            changed.display()
        )))
    }
}

/// A number for the content of every file, and for the target of every link.
fn fingerprint(path: &Path, exclude: &[String]) -> Result<BTreeMap<PathBuf, u64>> {
    let mut files = BTreeMap::new();
    let mut waiting = vec![path.to_owned()];
    while let Some(next) = waiting.pop() {
        if interrupt::requested() {
            return Err(Error::Interrupted);
        }
        let inside = next.strip_prefix(path).unwrap_or(&next).to_string_lossy().replace('\\', "/");
        if !inside.is_empty() && exclude.iter().any(|pattern| glob::covers(pattern, &inside)) {
            continue;
        }
        let failed = |e| Error::io("read", &next, &e);
        let kind = fs::symlink_metadata(&next).map_err(failed)?.file_type();
        let mut hash = DefaultHasher::new();
        if kind.is_dir() {
            for entry in fs::read_dir(&next).map_err(failed)? {
                waiting.push(entry.map_err(failed)?.path());
            }
            continue;
        } else if kind.is_symlink() {
            fs::read_link(&next).map_err(failed)?.hash(&mut hash);
        } else if kind.is_file() {
            fs::read(&next).map_err(failed)?.hash(&mut hash);
        }
        files.insert(next, hash.finish());
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_change_of_the_original_is_noticed() {
        let dir = std::env::temp_dir().join(format!("crashdummy-data-{}", std::process::id()));
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/a"), "1").unwrap();
        fs::write(dir.join("log"), "1").unwrap();
        let exclude = vec!["log".to_owned()];
        let original = Original { files: fingerprint(&dir, &exclude).unwrap(), path: dir.clone(), exclude };
        let said = |action: &dyn Fn()| {
            action();
            original.check().err().map(|error| error.to_string())
        };
        assert_eq!(said(&|| fs::write(dir.join("log"), "2").unwrap()), None);
        assert!(said(&|| fs::write(dir.join("sub/a"), "2").unwrap()).unwrap().contains("has changed"));
        assert_eq!(said(&|| fs::write(dir.join("sub/a"), "1").unwrap()), None);
        assert!(said(&|| fs::write(dir.join("new"), "").unwrap()).is_some());
        assert!(said(&|| fs::remove_dir_all(dir.join("sub")).unwrap()).is_some());
        fs::remove_dir_all(&dir).unwrap();
    }
}
