//! Removes temporary directories of earlier tests that were ended by force and could not
//! clean up. Every workspace holds an exclusive lock on a file in it while it is in use.
//! The system releases the lock when the process ends, however that happens, so a lock
//! that can be taken belongs to nobody.

use std::fs::{self, File};
use std::io;
use std::path::Path;

use crate::sandbox::remove_tree;

const NAME: &str = "lock";

/// Marks `root` as in use until the result is dropped.
pub fn hold(root: &Path) -> io::Result<File> {
    platform::create(&root.join(NAME))
}

/// Deletes the abandoned workspaces in `base`. Directories without a lock file, such as
/// those of `--keep`, stay.
pub fn sweep(base: &Path) {
    let Ok(entries) = fs::read_dir(base) else { return };
    for entry in entries.flatten() {
        if !is_workspace(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let path = entry.path();
        // Links are not followed, and directories of other users are none of our business.
        if fs::symlink_metadata(&path).is_ok_and(|data| data.is_dir() && platform::is_ours(&data))
            && let Some(lock) = platform::take(&path.join(NAME))
        {
            platform::release_before_removal(lock, || remove_tree(&path));
        }
    }
}

/// `crashdummy-<process id>-<eight hex digits>`
fn is_workspace(name: &str) -> bool {
    let Some((id, stamp)) = name.strip_prefix("crashdummy-").and_then(|rest| rest.split_once('-')) else {
        return false;
    };
    !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
        && stamp.len() == 8
        && stamp.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

    /// Locks the file before it gets its name, so that it is never seen without a lock.
    pub fn create(path: &Path) -> io::Result<File> {
        let unnamed = path.with_extension("new");
        let file = File::options().write(true).create_new(true).open(&unnamed)?;
        if !lock(&file) {
            return Err(io::Error::last_os_error());
        }
        fs::rename(&unnamed, path)?;
        Ok(file)
    }

    pub fn take(path: &Path) -> Option<File> {
        let file = File::options().write(true).custom_flags(libc::O_NOFOLLOW).open(path).ok()?;
        lock(&file).then_some(file)
    }

    pub fn release_before_removal(lock: File, remove: impl FnOnce()) {
        remove();
        drop(lock);
    }

    pub fn is_ours(data: &fs::Metadata) -> bool {
        // SAFETY: a plain system call that cannot fail.
        data.uid() == unsafe { libc::geteuid() }
    }

    fn lock(file: &File) -> bool {
        // SAFETY: the descriptor is open.
        unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    /// Opening a file without sharing it is a lock.
    pub fn create(path: &Path) -> io::Result<File> {
        File::options().write(true).create_new(true).share_mode(0).open(path)
    }

    pub fn take(path: &Path) -> Option<File> {
        File::options().write(true).share_mode(0).open(path).ok()
    }

    /// An open file cannot be deleted.
    pub fn release_before_removal(lock: File, remove: impl FnOnce()) {
        drop(lock);
        remove();
    }

    pub fn is_ours(_data: &fs::Metadata) -> bool {
        // The directory for temporary files belongs to one user.
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_workspaces_are_recognised() {
        assert!(is_workspace("crashdummy-1234-0a1b2c3d"));
        for name in ["crashdummy-1234", "crashdummy--0a1b2c3d", "crashdummy-test-1-0", "x-1-0a1b2c3d"] {
            assert!(!is_workspace(name), "{name}");
        }
    }

    #[test]
    fn abandoned_workspaces_go_and_others_stay() {
        let base = std::env::temp_dir().join(format!("crashdummy-stale-{}", std::process::id()));
        let [used, abandoned, kept] =
            ["00000001", "00000002", "00000003"].map(|stamp| base.join(format!("crashdummy-1-{stamp}")));
        for dir in [&used, &abandoned, &kept] {
            fs::create_dir_all(dir.join("t0000")).unwrap();
        }
        let lock = hold(&used).unwrap();
        drop(hold(&abandoned).unwrap());
        sweep(&base);
        assert!(used.exists() && !abandoned.exists() && kept.exists());
        drop(lock);
        sweep(&base);
        assert!(!used.exists() && kept.exists());
        fs::remove_dir_all(&base).unwrap();
    }
}
