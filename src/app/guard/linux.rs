//! Landlock: a process can give up the right to write outside some directories, for itself
//! and everything it starts. No special rights are needed.

use std::ffi::c_long;
use std::fs::{self, File};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;

pub use super::unix::can_write;

// From `linux/landlock.h`.
const WRITE_FILE: u64 = 1 << 1;
const REMOVE_DIR: u64 = 1 << 4;
const REMOVE_FILE: u64 = 1 << 5;
const MAKE_CHAR: u64 = 1 << 6;
const MAKE_DIR: u64 = 1 << 7;
const MAKE_REG: u64 = 1 << 8;
const MAKE_SOCK: u64 = 1 << 9;
const MAKE_FIFO: u64 = 1 << 10;
const MAKE_BLOCK: u64 = 1 << 11;
const MAKE_SYM: u64 = 1 << 12;
/// Since version 2. Before, moving a file to another directory was never possible.
const REFER: u64 = 1 << 13;
/// Since version 3. Before, a file could be emptied in spite of the protection.
const TRUNCATE: u64 = 1 << 14;
const VERSION: c_long = 3;

const WRITES: u64 = WRITE_FILE
    | REMOVE_DIR
    | REMOVE_FILE
    | MAKE_CHAR
    | MAKE_DIR
    | MAKE_REG
    | MAKE_SOCK
    | MAKE_FIFO
    | MAKE_BLOCK
    | MAKE_SYM
    | REFER
    | TRUNCATE;

const CREATE_RULESET_VERSION: u32 = 1;
const RULE_PATH_BENEATH: u32 = 1;

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
}

#[repr(C, packed)]
struct PathBeneathAttr {
    allowed_access: u64,
    parent_fd: i32,
}

#[derive(Debug)]
pub struct Inner {
    rules: OwnedFd,
}

impl Inner {
    pub fn new(allowed: &Path) -> Result<Self, String> {
        fs::create_dir(allowed).map_err(|e| format!("cannot create {}: {e}", allowed.display()))?;
        // SAFETY: with this flag, the call only returns the version.
        let version = unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                std::ptr::null::<RulesetAttr>(),
                0usize,
                CREATE_RULESET_VERSION,
            )
        };
        if version < VERSION {
            return Err("this needs Landlock as in Linux 6.2 or newer".to_owned());
        }
        let attr = RulesetAttr { handled_access_fs: WRITES };
        // SAFETY: `attr` outlives the call; a result that is not an error is a new descriptor.
        let rules = unsafe {
            let fd = libc::syscall(
                libc::SYS_landlock_create_ruleset,
                &raw const attr,
                size_of::<RulesetAttr>(),
                0,
            );
            if fd < 0 {
                return Err(format!("Landlock: {}", io::Error::last_os_error()));
            }
            OwnedFd::from_raw_fd(fd as i32)
        };
        let inner = Inner { rules };
        inner.allow(allowed, WRITES)?;
        // Terminals, the null device and shared memory; and settings of the process itself.
        for (dir, access) in [("/dev", WRITE_FILE | TRUNCATE), ("/dev/shm", WRITES), ("/proc", WRITE_FILE)] {
            if Path::new(dir).is_dir() {
                inner.allow(Path::new(dir), access)?;
            }
        }
        Ok(inner)
    }

    fn allow(&self, dir: &Path, access: u64) -> Result<(), String> {
        let failed = |error: io::Error| format!("Landlock: {}: {error}", dir.display());
        let dir = File::open(dir).map_err(failed)?;
        let attr = PathBeneathAttr { allowed_access: access, parent_fd: dir.as_raw_fd() };
        // SAFETY: both descriptors are open and `attr` outlives the call.
        let added = unsafe {
            libc::syscall(
                libc::SYS_landlock_add_rule,
                self.rules.as_raw_fd(),
                RULE_PATH_BENEATH,
                &raw const attr,
                0,
            )
        };
        if added == 0 { Ok(()) } else { Err(failed(io::Error::last_os_error())) }
    }

    /// There is no gap that would have to be watched.
    pub fn check(&self) -> Result<(), String> {
        Ok(())
    }

    /// The command, which will give up its rights before it starts.
    pub fn protect(&self, mut command: Command) -> Command {
        let rules = self.rules.as_raw_fd();
        // SAFETY: only system calls between fork and exec. `self` has to stay alive until
        // the command is started, or else this fails and the command does not start.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
                    || libc::syscall(libc::SYS_landlock_restrict_self, rules, 0) != 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        command
    }
}
