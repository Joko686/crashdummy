use std::ops::ControlFlow;
use std::time::Duration;

use super::strike::{self, Strike};
use crate::context::Context;
use crate::error::Result;
use crate::evidence::{self, Run, Seen};
use crate::model::{Group, Severity};
use crate::problems::{Problem, Problems};
use crate::sandbox::Sandbox;
use crate::scenario::{Info, Outcome, Scenario};
use crate::tree::{Change, Entry, Tree};

/// Kills the command and looks at the files before anything else touches them.
pub struct Torn;

const ID: &str = "kill-torn";

/// Something wrong with one file.
#[derive(Debug, PartialEq, Eq)]
struct Damage {
    path: String,
    what: String,
    /// Half a file, or a lost one. Otherwise the content is merely unknown.
    torn: bool,
}

impl Scenario for Torn {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "Killed: no torn files",
            group: Group::Interruption,
            severity: Severity::Critical,
            about: "Kills the command at many moments; every file should be old, complete or absent, never cut off.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let baseline = ctx.baseline;
        if !baseline.writes.is_empty() && baseline.writes.iter().all(|path| baseline.volatile.contains(path))
        {
            return Ok(Outcome::skip(
                "every file it writes differs between normal runs, so a torn one cannot be recognised",
            ));
        }
        // Never run in: the files before the command, to compare content with.
        let original = ctx.sandbox()?;
        let mut torn = Problems::default();
        let mut unknown = Problems::default();
        let tally = strike::each(ctx, |strike| {
            let (bad, odd) = inspect(ctx, &strike.sandbox, &original)?.into_iter().partition(|d| d.torn);
            torn.attempt(problems(ctx, strike, bad));
            unknown.attempt(problems(ctx, strike, odd));
            Ok(if torn.is_clear() { ControlFlow::Break(()) } else { ControlFlow::Continue(()) })
        })?;
        ctx.discard(&original);

        let killed = tally.text();
        Ok(if tally.landed == 0 {
            Outcome::skip(strike::never_landed(ctx))
        } else if !torn.is_empty() {
            let hits = torn.attempts();
            Outcome::fail(
                format!("{killed}, {hits} of them left a torn file"),
                torn.findings(ctx.options(), ID, &tally.kills()),
            )
        } else if !unknown.is_empty() {
            let hits = unknown.attempts();
            Outcome::warn(
                format!("{killed}, {hits} of them left a file neither old nor new"),
                unknown.findings(ctx.options(), ID, &tally.kills()),
            )
        } else if baseline.writes.is_empty() {
            Outcome::pass(format!("{killed}; the command changes no {}files here", compared(ctx)))
        } else {
            Outcome::pass(format!("{killed}, no torn files {}", tally.stake()))
        })
    }
}

/// Ignored files are invisible, so without them "changes no files" would be a guess.
pub(super) fn compared(ctx: &Context) -> &'static str {
    if ctx.options().ignore.is_empty() { "" } else { "compared " }
}

fn problems(ctx: &Context, strike: &Strike, damages: Vec<Damage>) -> Vec<Problem> {
    let seen = |path: &str| {
        if !evidence::wanted(ctx) {
            return Seen::default();
        }
        Seen {
            moment: Some(strike.millis()),
            runs: vec![Run::new("the killed run", &strike.run)],
            files: vec![evidence::compare(ctx, &strike.sandbox.work, path)],
        }
    };
    let problem = |damage: Damage| Problem {
        seen: seen(&damage.path),
        summary: format!("{}: {} is {}", strike.when(), damage.path, damage.what),
        key: damage.path,
        details: strike.caution().into_iter().collect(),
        moments: vec![strike.at()],
    };
    damages.into_iter().map(problem).collect()
}

fn inspect(ctx: &Context, sandbox: &Sandbox, original: &Sandbox) -> Result<Vec<Damage>> {
    let baseline = ctx.baseline;
    let tree = settled(ctx, sandbox)?;
    let new = tree.diff(sandbox, &baseline.after, &baseline.reference, &baseline.volatile);
    let old = tree.diff(sandbox, &baseline.before, original, &baseline.volatile);
    let mut damages = Vec::new();

    // Missing outputs are fine, unless the file existed all the time.
    for path in new.missing.iter().filter(|path| baseline.before.entries.contains_key(*path)) {
        damages.push(Damage { path: path.clone(), what: "lost".to_owned(), torn: true });
    }
    for (path, change) in &new.changed {
        let was = baseline.before.entries.get(path);
        if was.is_some() && was == tree.entries.get(path) {
            continue;
        }
        let shortened = old.changed.iter().find_map(|(p, change)| match change {
            Change::Truncated { have, want } if p == path => Some((*have, *want)),
            _ => None,
        });
        let (what, torn) = match (change, shortened) {
            (Change::Truncated { have: 0, want }, _) => (format!("empty instead of {want} bytes long"), true),
            (Change::Truncated { have, want }, _) => (format!("cut off after {have} of {want} bytes"), true),
            (_, Some((have, want))) => (format!("shortened from {want} to {have} bytes"), true),
            (Change::Content { .. }, None) => ("neither in its old nor in its new state".to_owned(), false),
            (Change::Kind, None) => ("a different kind of file than before or after a run".to_owned(), false),
        };
        damages.push(Damage { path: path.clone(), what, torn });
    }
    // Files that the command deletes in the end but has altered before. New files that
    // are not part of the result are temporary ones and none of our business.
    for (path, _) in old.changed.iter().filter(|(path, _)| new.extra.contains(path)) {
        let what = "changed, although a complete run deletes it".to_owned();
        damages.push(Damage { path: path.clone(), what, torn: false });
    }
    Ok(damages)
}

/// Right after a kill, a virus scanner or indexer may hold a file for a moment.
fn settled(ctx: &Context, sandbox: &Sandbox) -> Result<Tree> {
    let baseline = ctx.baseline;
    let blocked = |tree: &Tree| {
        tree.entries.iter().any(|(path, entry)| {
            *entry == Entry::Unreadable
                && baseline.after.entries.get(path) != Some(entry)
                && baseline.before.entries.get(path) != Some(entry)
        })
    };
    let mut tree = ctx.tree(sandbox)?;
    for _ in 0..10 {
        if !blocked(&tree) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
        tree = ctx.tree(sandbox)?;
    }
    Ok(tree)
}
