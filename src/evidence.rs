//! What a check saw when something went wrong, kept for `--bundle`. Without that option
//! nothing is collected. Files are copied below the workspace, since the sandboxes are
//! gone by the time the bundle is written.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::context::Context;
use crate::runner::Finished;
use crate::tree::Diff;

/// More affected files than this are only named in the finding.
const FILES: usize = 20;

/// Attached to a finding; not part of the report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Evidence {
    pub check: String,
    /// Options for the reproduce command of this finding, e.g. `--kill-at 4,5`.
    pub args: Vec<String>,
    pub seen: Seen,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    /// When the command was killed, in milliseconds.
    pub moment: Option<u64>,
    pub runs: Vec<Run>,
    pub files: Vec<Saved>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub title: String,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// One affected file. A copy is missing if there was no regular file at the path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Saved {
    /// Relative to the working directory, `/`-separated.
    pub path: String,
    /// As found after the kill, or after the runs if nothing was killed.
    pub broken: Option<PathBuf>,
    /// After the run that followed the kill; only if there was one.
    pub after_rerun: Option<PathBuf>,
    /// After a normal run.
    pub intact: Option<PathBuf>,
}

impl Run {
    pub fn new(title: impl Into<String>, run: &Finished) -> Self {
        Run { title: title.into(), stdout: run.stdout.clone(), stderr: run.stderr.clone() }
    }
}

/// Is evidence wanted at all?
pub fn wanted(ctx: &Context) -> bool {
    ctx.options().bundle.is_some()
}

/// Copies one file away. Links are not followed: they may lead anywhere.
pub fn save(ctx: &Context, work: &Path, path: &str) -> Option<PathBuf> {
    copy_to(ctx.scratch(), &work.join(path))
}

/// The same below the directory `scratch` of the workspace.
pub(crate) fn copy_to(scratch: &Path, from: &Path) -> Option<PathBuf> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    if !fs::symlink_metadata(from).ok()?.is_file() {
        return None;
    }
    let dir = scratch.join("evidence");
    fs::create_dir_all(&dir).ok()?;
    let to = dir.join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
    fs::copy(from, &to).ok()?;
    Some(to)
}

/// A file as it is now in `work` and as a normal run leaves it.
pub fn compare(ctx: &Context, work: &Path, path: &str) -> Saved {
    Saved {
        path: path.to_owned(),
        broken: save(ctx, work, path),
        after_rerun: None,
        intact: save(ctx, &ctx.baseline.reference.work, path),
    }
}

/// The paths that differ, without those of directories.
pub fn affected(diff: &Diff) -> impl Iterator<Item = &String> {
    diff.changed.iter().map(|(path, _)| path).chain(&diff.missing).chain(&diff.extra)
}

/// Every affected file of a run that was not killed.
pub fn files(ctx: &Context, work: &Path, diff: &Diff) -> Vec<Saved> {
    affected(diff).take(FILES).map(|path| compare(ctx, work, path)).collect()
}
