//! Runs a command with its output on a terminal, for behaviour that only shows there,
//! such as colour. The same promises as in [`runner`](crate::runner) hold: the whole
//! process tree is gone afterwards, also after a timeout, Ctrl-C or an error.

use std::time::{Duration, Instant};

use crate::error::{Error, Result};
use crate::interrupt;
use crate::runner::{Exit, Finished, RunSpec};

#[cfg(unix)]
#[path = "unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;

const COLUMNS: u16 = 120;
const ROWS: u16 = 40;

/// Runs to completion or to the timeout. Standard input is not the terminal but what the
/// spec says, so that a command which asks questions there gets the usual end-of-file.
/// `stdout` of the result holds everything that arrived at the terminal.
/// `RunSpec::stdout` and `RunSpec::kill_after` have no meaning here.
pub fn run(spec: &RunSpec) -> Result<Finished> {
    // Dropping it, as every early return does, kills the tree.
    let mut session = platform::Session::start(spec)?;
    let started = Instant::now();
    let mut timed_out = false;
    while !session.has_exited()? {
        if interrupt::requested() {
            return Err(Error::Interrupted);
        }
        if started.elapsed() >= spec.timeout {
            timed_out = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let duration = started.elapsed();
    let (exit, stdout) = session.finish()?;
    Ok(Finished { exit: if timed_out { Exit::TimedOut } else { exit }, duration, stdout, stderr: Vec::new() })
}
