//! A deep working directory that is still legal without any special setting.

use std::path::{Path, PathBuf};

use super::moved::{leaf, run_in, sandbox_below};
use crate::context::Context;
use crate::error::Result;
use crate::model::{Group, Severity};
use crate::scenario::{Info, Outcome, Scenario};

pub(super) struct LongPath;

/// Room for temporary names such as `out.txt.tmp-12345` next to the known files.
const MARGIN: usize = 16;
/// Longest name of one directory level.
const LEVEL: usize = 40;

impl Scenario for LongPath {
    fn info(&self) -> Info {
        Info {
            id: "path-long",
            title: "Very deep directory",
            group: Group::Paths,
            severity: Severity::Minor,
            about: "Runs the command in a long but legal path; the result should be the same.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let baseline = ctx.baseline;
        let longest = baseline
            .before
            .entries
            .keys()
            .chain(baseline.after.entries.keys())
            .chain(&baseline.writes)
            .map(|path| length(Path::new(path)))
            .max()
            .unwrap_or(0);
        let Some(target) = target(longest) else {
            return Ok(Outcome::skip(format!(
                "no room for a long path: the directory already holds names of {longest} characters"
            )));
        };
        // <outer>/w/<filler>/<leaf>
        let fixed =
            length(&baseline.reference.outer) + "/w/".len() + "/".len() + length(Path::new(leaf(ctx)));
        let Some(filler) = target.checked_sub(fixed).filter(|&n| n > 0) else {
            return Ok(Outcome::skip("no room for a long path: the temporary directory is already deep"));
        };
        let sandbox = sandbox_below(ctx, &deep(filler))?;
        let total = length(&sandbox.work);
        run_in(ctx, self.info().id, &sandbox, &format!("in a path of {total} characters"))
    }
}

/// How long the working directory should be, if the files below it leave enough room.
fn target(longest: usize) -> Option<usize> {
    let below = 1 + longest.max(12) + MARGIN;
    if cfg!(windows) {
        // MAX_PATH is 260 including the final zero.
        259_usize.checked_sub(below).filter(|&n| n >= 160)
    } else {
        let limit = if cfg!(target_os = "linux") { 4096 } else { 1024 };
        Some(520).filter(|n| n + below < limit)
    }
}

/// Nested directories whose relative path is exactly `length` characters long.
fn deep(length: usize) -> PathBuf {
    let mut path = PathBuf::new();
    let mut left = length;
    while left > LEVEL {
        // Never leave a single character, which would be only the separator.
        let level = if left == LEVEL + 1 { LEVEL - 1 } else { LEVEL };
        path.push("d".repeat(level));
        left -= level + 1;
    }
    path.push("d".repeat(left));
    path
}

/// Length as the operating system counts it: UTF-16 units on Windows, bytes elsewhere.
fn length(path: &Path) -> usize {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str().encode_wide().count()
    }
    #[cfg(not(windows))]
    {
        path.as_os_str().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filler_has_exactly_the_requested_length() {
        for wanted in 1..300 {
            let path = deep(wanted);
            assert_eq!(length(&path), wanted, "{}", path.display());
            assert!(path.iter().all(|level| !level.is_empty() && level.len() <= LEVEL));
        }
    }

    #[test]
    #[cfg(windows)]
    fn stays_below_the_windows_limit() {
        assert_eq!(target(30).map(|n| n + 1 + 30 + MARGIN), Some(259));
        assert_eq!(target(100), None);
    }
}
