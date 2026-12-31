//! Takes away the right to create files in a directory tree, and gives it back.

use std::path::Path;

pub(super) use platform::Lock;

/// Whether a new file or directory can still be made there, whatever the permissions say.
pub(super) fn writable(dir: &Path) -> bool {
    let file = dir.join("crashdummy-probe-file");
    let folder = dir.join("crashdummy-probe-dir");
    let made_file = std::fs::OpenOptions::new().write(true).create_new(true).open(&file).is_ok();
    let made_folder = std::fs::create_dir(&folder).is_ok();
    if made_file {
        let _ = std::fs::remove_file(&file);
    }
    if made_folder {
        let _ = std::fs::remove_dir(&folder);
    }
    made_file || made_folder
}

#[cfg(unix)]
mod platform {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use crate::error::{Error, Result};

    /// Write permission is removed until this is dropped.
    pub struct Lock {
        before: Vec<(PathBuf, Permissions)>,
    }

    impl Lock {
        pub fn new(root: &Path) -> Result<Lock> {
            let mut lock = Lock { before: Vec::new() };
            lock.directory(root)?;
            Ok(lock)
        }

        fn directory(&mut self, dir: &Path) -> Result<()> {
            for entry in fs::read_dir(dir).map_err(|e| Error::io("read", dir, &e))? {
                let entry = entry.map_err(|e| Error::io("read", dir, &e))?;
                // `file_type` does not follow links, so nothing outside is touched.
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    self.directory(&entry.path())?;
                }
            }
            let permissions = fs::metadata(dir).map_err(|e| Error::io("read", dir, &e))?.permissions();
            let locked = Permissions::from_mode(permissions.mode() & !0o222);
            fs::set_permissions(dir, locked).map_err(|e| Error::io("protect", dir, &e))?;
            self.before.push((dir.to_owned(), permissions));
            Ok(())
        }
    }

    impl Drop for Lock {
        fn drop(&mut self) {
            for (dir, permissions) in self.before.drain(..).rev() {
                let _ = fs::set_permissions(dir, permissions);
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use crate::error::{Error, Result};

    /// The "Everyone" group, by number because its name is translated.
    const EVERYONE: &str = "*S-1-1-0";

    /// A deny entry in the access list until this is dropped. The read-only attribute
    /// would not do: Windows ignores it on directories.
    pub struct Lock {
        root: PathBuf,
    }

    impl Lock {
        pub fn new(root: &Path) -> Result<Lock> {
            let lock = Lock { root: root.to_owned() };
            // Add files (WD) and add directories (AD), inherited by directories only,
            // so that existing files stay writable as they do on Unix.
            icacls(root, &["/deny", &format!("{EVERYONE}:(CI)(WD,AD)")])?;
            Ok(lock)
        }
    }

    impl Drop for Lock {
        fn drop(&mut self) {
            let _ = icacls(&self.root, &["/remove:d", EVERYONE]);
        }
    }

    /// Not through the runner, which stops its child on Ctrl-C and would so skip the
    /// clean-up.
    fn icacls(dir: &Path, args: &[&str]) -> Result<()> {
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let status = Command::new(PathBuf::from(system).join(r"System32\icacls.exe"))
            .arg(dir)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| Error::msg(format!("cannot run icacls: {e}")))?;
        if status.success() {
            Ok(())
        } else {
            Err(Error::msg(format!("icacls could not change the permissions of {}", dir.display())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_the_whole_tree_and_unlocks_it_again() {
        let root = std::env::temp_dir().join(format!("crashdummy-lock-{}", std::process::id()));
        let inner = root.join("a b").join("c");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("kept.txt"), "old").unwrap();

        let lock = Lock::new(&root).unwrap();
        // Root on Unix may write anyway; the check skips itself in that case.
        let effective = !writable(&root);
        let deep_too = !writable(&inner);
        let existing = std::fs::write(inner.join("kept.txt"), "new");
        drop(lock);

        assert_eq!(effective, deep_too);
        assert!(existing.is_ok(), "{existing:?}");
        assert!(writable(&root) && writable(&inner));
        std::fs::remove_dir_all(&root).unwrap();
        if cfg!(windows) {
            assert!(effective, "the deny entry had no effect");
        }
    }
}
