//! The command in a directory with an awkward name must do what it does elsewhere.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use super::{compare, confirmed_output, evidence};
use crate::context::Context;
use crate::error::Result;
use crate::model::{Group, Severity, Verdict};
use crate::sandbox::Sandbox;
use crate::scenario::{Info, Outcome, Scenario};

pub(super) struct Spaces;
pub(super) struct Unicode;

impl Scenario for Spaces {
    fn info(&self) -> Info {
        Info {
            id: "path-spaces",
            title: "Spaces in the path",
            group: Group::Paths,
            severity: Severity::Major,
            about: "Runs the command below directories with spaces and parentheses; the result should be the same.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let sandbox = sandbox_below(ctx, Path::new("my project (1)/with  spaces"))?;
        run_in(ctx, self.info().id, &sandbox, "in a path with spaces")
    }
}

impl Scenario for Unicode {
    fn info(&self) -> Info {
        Info {
            id: "path-unicode",
            title: "Non-ASCII characters in path",
            group: Group::Paths,
            severity: Severity::Major,
            about: "Runs the command below a directory with umlauts and Chinese text; the result should be the same.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        // No spaces here, so that a failure has one cause.
        let sandbox = sandbox_below(ctx, Path::new("Prüfung-ñ-測試"))?;
        run_in(ctx, self.info().id, &sandbox, "in a path with non-ASCII characters")
    }
}

/// The usual name of the working directory, which some tools put into their output.
pub(super) fn leaf<'a>(ctx: &Context<'a>) -> &'a OsStr {
    ctx.baseline.reference.work.file_name().unwrap_or(OsStr::new("work"))
}

/// A sandbox whose working directory is `<prefix>/<usual name>`.
pub(super) fn sandbox_below(ctx: &Context, prefix: &Path) -> Result<Sandbox> {
    let relative = prefix.join(leaf(ctx));
    let mut sandbox = ctx.sandbox_at(&relative)?;
    sandbox.work = stored_spelling(sandbox.outer.join("w"), &relative);
    Ok(sandbox)
}

/// The path as the file system stored it. macOS may keep another Unicode normalisation
/// form than the one asked for, and the command reports the stored one.
fn stored_spelling(mut path: PathBuf, relative: &Path) -> PathBuf {
    for wanted in relative.components() {
        // Every level above and including the working directory has exactly one entry.
        let stored = fs::read_dir(&path).ok().and_then(|mut entries| entries.next()?.ok());
        match stored {
            Some(entry) => path.push(entry.file_name()),
            None => path.push(wanted),
        }
    }
    path
}

/// Another fresh copy at the same place below its temporary directory.
fn twin(ctx: &Context, sandbox: &Sandbox) -> Result<Sandbox> {
    let place = sandbox.outer.join("w");
    let relative = sandbox.work.strip_prefix(&place).unwrap_or(Path::new("work"));
    let mut twin = ctx.sandbox_at(relative)?;
    twin.work = twin.outer.join("w").join(relative);
    Ok(twin)
}

/// Runs the command in `sandbox` and compares the result with the baseline.
pub(super) fn run_in(ctx: &Context, id: &str, sandbox: &Sandbox, place: &str) -> Result<Outcome> {
    let run = ctx.run(&ctx.spec(sandbox)?)?;
    let judgement = ctx.judge(sandbox, &run)?;
    let output = confirmed_output(ctx, sandbox, &run, || {
        let sandbox = twin(ctx, sandbox)?;
        let run = ctx.run(&ctx.spec(&sandbox)?)?;
        Ok((sandbox, run))
    })?;
    let relative = sandbox.work.strip_prefix(&sandbox.outer).unwrap_or(&sandbox.work).display().to_string();
    ctx.discard(sandbox);

    let verdict = compare(&judgement);
    let mut details = evidence(&judgement, &run);
    let (problem, verdict) = match (judgement.problem(), output) {
        (Some(problem), _) => (problem, verdict),
        (None, Some(change)) => (change, Verdict::Warn),
        (None, None) => return Ok(Outcome::pass(format!("same result {place}"))),
    };
    details.push(format!("working directory: <temp>/{}", relative.replace('\\', "/")));
    let finding = ctx.finding(id, &[], format!("{place}: {problem}"), details);
    Ok(if verdict == Verdict::Warn {
        Outcome::warn(format!("output differs {place}"), vec![finding])
    } else {
        Outcome::fail(format!("breaks {place}"), vec![finding])
    })
}
