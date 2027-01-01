//! Where an app runs: its working directory and a home directory of its own.
//!
//! Apps write down where their files are. So that this stays true, every run happens at the
//! same place, and the files are exchanged between runs: an [`Image`] is a copy of all of
//! them.

use std::fs;
use std::path::{Path, PathBuf};

use super::{facts, strike};
use crate::error::{Error, Result};
use crate::runner::Env;
use crate::sandbox::{copy_plain, remove_tree};

#[derive(Debug, Clone)]
pub struct Place {
    /// Holds everything below; the app can write nowhere else.
    pub outer: PathBuf,
    pub work: PathBuf,
    pub home: PathBuf,
    pub tmp: PathBuf,
}

/// The files of an app at some moment.
#[derive(Debug, Clone)]
pub struct Image {
    pub work: PathBuf,
    pub home: PathBuf,
}

/// What exists in every home directory.
const FOLDERS: &[&str] = if cfg!(windows) {
    &[r"AppData\Roaming", r"AppData\Local", r"AppData\LocalLow", "Documents", "Desktop", "Downloads"]
} else if cfg!(target_os = "macos") {
    &["Library/Application Support", "Library/Preferences", "Library/Caches", "Documents", "Desktop"]
} else {
    &[".config", ".cache", ".local/share", ".local/state", "Documents", "Desktop"]
};

impl Place {
    /// `leaf` is the name of the working directory.
    pub fn new(outer: &Path, leaf: &Path) -> Self {
        Self::named(outer, Path::new("home"), leaf)
    }

    /// The same with another name for the home directory.
    pub fn named(outer: &Path, home: &Path, leaf: &Path) -> Self {
        Place {
            work: outer.join("w").join(leaf),
            home: outer.join(home),
            tmp: outer.join("tmp"),
            outer: outer.to_owned(),
        }
    }

    /// Removes what is here and brings in the files of the image.
    pub fn reset(&self, image: &Image) -> Result<()> {
        // The directory itself stays: it has the rights that the guard gave it.
        for entry in fs::read_dir(&self.outer).map_err(|e| Error::io("read", &self.outer, &e))?.flatten() {
            remove_tree(&entry.path());
            if entry.path().exists() {
                return Err(Error::msg(format!("cannot remove {} after a run", entry.path().display())));
            }
        }
        for dir in [&self.work, &self.home, &self.tmp] {
            fs::create_dir_all(dir).map_err(|e| Error::io("create", dir, &e))?;
        }
        copy_plain(&image.work, &self.work)?;
        copy_plain(&image.home, &self.home)?;
        self.look_old();
        Ok(())
    }

    /// Some systems count file times in steps of several milliseconds. A quick write would go
    /// unnoticed in a file that was copied just now. Windows keeps the old time in copies.
    fn look_old(&self) {
        if cfg!(windows) {
            return;
        }
        let then = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        for root in [&self.work, &self.home] {
            facts::walk(root, &mut |path| {
                if let Ok(file) = fs::File::open(path) {
                    let _ = file.set_modified(then);
                }
            });
        }
    }

    /// The file that a report calls `shown`.
    pub fn find(&self, shown: &str) -> PathBuf {
        strike::find(&self.work, &self.home, shown)
    }

    /// Keeps a copy of the files as they are now in the new directory `dir`.
    pub fn save(&self, dir: &Path) -> Result<Image> {
        let image = Image { work: dir.join("w"), home: dir.join("home") };
        for to in [&image.work, &image.home] {
            fs::create_dir_all(to).map_err(|e| Error::io("create", to, &e))?;
        }
        copy_plain(&self.work, &image.work)?;
        copy_plain(&self.home, &image.home)?;
        Ok(image)
    }

    /// Variables that lead to this place instead of the user's own directories.
    pub fn env(&self) -> Env {
        let mut env = Env::default();
        for name in ["TMPDIR", "TEMP", "TMP"] {
            env.set(name, &self.tmp);
        }
        env.set("PWD", &self.work);
        env.remove("OLDPWD");
        env.set("HOME", &self.home);
        if cfg!(windows) {
            env.set("USERPROFILE", &self.home);
            env.set("APPDATA", self.home.join(r"AppData\Roaming"));
            env.set("LOCALAPPDATA", self.home.join(r"AppData\Local"));
            let home = self.home.to_string_lossy();
            if let Some((drive, rest)) = home.split_once(':') {
                env.set("HOMEDRIVE", format!("{drive}:"));
                env.set("HOMEPATH", rest);
            }
            for name in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
                env.remove(name);
            }
        } else {
            for name in ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"] {
                env.remove(name);
            }
            // Mac apps ask the system for the home directory, which looks at this.
            env.set("CFFIXED_USER_HOME", &self.home);
            // Services of the desktop store settings on behalf of apps, in the real place.
            env.set("DBUS_SESSION_BUS_ADDRESS", "disabled:");
        }
        env
    }
}

impl Image {
    /// An app that has never been used: the files of the tested directory and an empty home.
    pub fn unused(work: PathBuf, home: PathBuf) -> Result<Self> {
        for folder in FOLDERS {
            let folder = home.join(folder);
            fs::create_dir_all(&folder).map_err(|e| Error::io("create", &folder, &e))?;
        }
        Ok(Image { work, home })
    }

    /// The file that a report calls `shown`.
    pub fn find(&self, shown: &str) -> PathBuf {
        strike::find(&self.work, &self.home, shown)
    }

    /// Removes the copy, which has to come from [`Place::save`].
    pub fn discard(&self) {
        if let Some(dir) = self.home.parent() {
            remove_tree(dir);
        }
    }
}

/// The user's directories that the app must not be able to change.
pub fn real_folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> =
        ["APPDATA", "LOCALAPPDATA", "USERPROFILE", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME"]
            .iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .collect();
    // What the system says, whatever the variables say.
    folders.extend(std::env::home_dir());
    folders.sort();
    folders.dedup();
    folders
}
