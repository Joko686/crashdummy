//! An app that is running under the [`Guard`](super::guard::Guard).

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::app::guard::Guard;
use crate::error::{Error, Result};
use crate::runner::{Capture, Env, Exit};

#[cfg(unix)]
#[path = "unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;

/// How to start the app.
#[derive(Debug, Clone)]
pub struct Launch {
    /// A resolved executable.
    pub path: PathBuf,
    pub args: Vec<OsString>,
    pub dir: PathBuf,
    pub env: Env,
}

/// A running app with everything it has started. Dropping it ends all of that.
#[derive(Debug)]
pub struct App {
    process: platform::Process,
    started: Instant,
    stdout: Capture,
    stderr: Capture,
    exit: Option<Exit>,
    gone: bool,
}

/// How long ended processes may take to disappear.
const LONGEST_END: Duration = Duration::from_secs(5);

impl App {
    pub fn start(launch: &Launch, guard: &Guard) -> Result<App> {
        let (process, stdout, stderr) = platform::start(launch, guard)
            .map_err(|e| Error::msg(format!("cannot start {}: {e}", launch.path.display())))?;
        let started = Instant::now();
        Ok(App {
            process,
            started,
            stdout: Capture::start(Some(stdout), None),
            stderr: Capture::start(Some(stderr), None),
            exit: None,
            gone: false,
        })
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// How the process that was started has ended, if it has. Others may still be running.
    pub fn exit(&mut self) -> Result<Option<Exit>> {
        if self.exit.is_none() {
            self.exit = self
                .process
                .exit()
                .map_err(|e| Error::msg(format!("cannot tell whether the app is running: {e}")))?;
        }
        Ok(self.exit)
    }

    /// The names of all processes of the app that are running, without those that only belong
    /// to the system, such as the window of a console.
    pub fn running(&self) -> Vec<String> {
        self.process.running()
    }

    /// What it has printed so far.
    pub fn output(&self) -> (Vec<u8>, Vec<u8>) {
        (self.stdout.peek(), self.stderr.peek())
    }

    /// Ends every process of the app at once, and makes sure of it.
    pub fn kill(&mut self) -> Result<()> {
        let deadline = Instant::now() + LONGEST_END;
        loop {
            self.process.kill();
            // Also takes note of the end, without which an id can never be used again.
            self.exit()?;
            let left = self.running();
            if left.is_empty() {
                self.gone = true;
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(Error::msg(format!(
                    "these processes of the app do not end: {}",
                    left.join(", ")
                )));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if !self.gone {
            let _ = self.kill();
        }
    }
}
