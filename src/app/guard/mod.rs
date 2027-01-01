//! Keeps an app from changing anything outside its test directory.
//!
//! Environment variables only ask an app to store its files elsewhere. Some ask the
//! system for the real place, or have it written down somewhere. Therefore the system
//! itself refuses every write outside one directory: with a restricted token on
//! Windows, Landlock on Linux and a sandbox profile on macOS. Reading stays possible.
//!
//! The protection is tried out before the first app starts. If it does not hold, there is
//! no test.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
pub(crate) mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
pub(crate) mod platform;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
pub(crate) mod platform;
#[cfg(unix)]
mod unix;

/// The protection, already proven. Apps started with it can write to one directory only.
#[derive(Debug)]
pub struct Guard {
    pub(crate) inner: platform::Inner,
}

impl Guard {
    /// Creates the directory `allowed` for the apps to write to, and checks with the
    /// existing directories among `real` that nothing else can be written to.
    pub fn new(allowed: &Path, real: &[PathBuf]) -> Result<Self> {
        let inner = platform::Inner::new(allowed).map_err(|reason| refusal(&reason))?;
        if !platform::can_write(&inner, allowed).map_err(|reason| refusal(&reason))? {
            return Err(refusal("an app could not write to its test directory either"));
        }
        for dir in real.iter().filter(|dir| dir.is_dir()) {
            if platform::can_write(&inner, dir).map_err(|reason| refusal(&reason))? {
                return Err(refusal(&format!("an app could still write to {}", dir.display())));
            }
        }
        Ok(Guard { inner })
    }

    /// To be called after every run of an app. `Err` if it got around the protection, which
    /// has to end the test.
    pub fn check(&self) -> Result<()> {
        self.inner.check().map_err(|what| {
            Error::msg(format!("stopped, because your real files may not be safe from this app: {what}"))
        })
    }
}

fn refusal(reason: &str) -> Error {
    Error::msg(format!(
        "your real files cannot be protected from the app, so it was not started: {reason}\n\
         apps are killed while they write, and crashdummy does that only where the system \
         keeps them away from your settings"
    ))
}
