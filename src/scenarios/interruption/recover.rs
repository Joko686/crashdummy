use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::path::PathBuf;

use super::accepted::Accepted;
use super::strike::{self, Strike};
use super::torn::compared;
use crate::context::{Context, Judgement};
use crate::crash;
use crate::error::Result;
use crate::evidence::{self, Run, Saved, Seen};
use crate::model::{Group, Severity};
use crate::problems::{Problem, Problems};
use crate::runner::{Exit, Finished};
use crate::scenario::{Info, Outcome, Scenario};
use crate::tree::Tree;

/// Kills the command and then runs it again, undisturbed, in what is left.
pub struct Recover;

const ID: &str = "kill-recover";

impl Scenario for Recover {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "Killed: next run recovers",
            group: Group::Interruption,
            severity: Severity::Critical,
            about: "Kills the command and runs it again in the same directory; the second run should end normally.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let accepted = Accepted::default();
        let mut failures = Problems::default();
        let mut leftovers = Problems::default();
        let tally = strike::each(ctx, |strike| {
            // Before the next run touches anything.
            let killed = if evidence::wanted(ctx) { Some(AfterKill::keep(ctx, strike)?) } else { None };
            let rerun = ctx.run(&ctx.spec(&strike.sandbox)?)?;
            let judgement = accepted.judge(ctx, &strike.sandbox, &rerun)?;
            let Some(problem) = judgement.problem() else {
                return Ok(ControlFlow::Continue(()));
            };
            let mut shown = describe(strike, &rerun, &judgement, &problem);
            if let Some(killed) = killed {
                shown.seen = killed.seen(ctx, strike, &rerun, &judgement);
            }
            let shown = vec![shown];
            if only_leftovers(&judgement) {
                leftovers.attempt(shown);
            } else {
                failures.attempt(shown);
            }
            // Waiting for one more hanging run would not tell anything new.
            let enough = failures.is_clear() || rerun.exit == Exit::TimedOut;
            Ok(if enough { ControlFlow::Break(()) } else { ControlFlow::Continue(()) })
        })?;
        accepted.discard(ctx);

        let killed = tally.text();
        Ok(if tally.landed == 0 {
            Outcome::skip(strike::never_landed(ctx))
        } else if !failures.is_empty() {
            let hits = failures.attempts();
            Outcome::fail(
                format!("{killed}, the next run went wrong after {hits} of them"),
                failures.findings(ctx.options(), ID, &tally.kills()),
            )
        } else if !leftovers.is_empty() {
            let hits = leftovers.attempts();
            Outcome::warn(
                format!("{killed}, always recovered, but files were left over after {hits} of them"),
                leftovers.findings(ctx.options(), ID, &tally.kills()),
            )
        } else if ctx.baseline.writes.is_empty() {
            Outcome::pass(format!(
                "{killed}, always recovered; the command changes no {}files here",
                compared(ctx)
            ))
        } else {
            Outcome::pass(format!("{killed}, always recovered {}", tally.stake()))
        })
    }
}

/// The run itself was fine and all files are right; there are just more of them.
fn only_leftovers(judgement: &Judgement) -> bool {
    judgement.exit_ok
        && judgement.crash.is_none()
        && judgement.verify.is_none()
        && judgement.diff.only_extra()
}

fn describe(strike: &Strike, rerun: &Finished, judgement: &Judgement, problem: &str) -> Problem {
    let run_failed = !judgement.exit_ok || judgement.crash.is_some() || judgement.verify.is_some();
    let lines = judgement.diff.lines();
    let mut details: Vec<String> = Vec::new();
    // Without a failed run, the headline already is the first line.
    details.extend(lines.iter().skip(usize::from(!run_failed)).take(5).cloned());
    details.extend(crash::stderr_tail(rerun, 3));
    details.extend(strike.caution());
    let summary = format!("{}, then run again: {problem}", strike.when());
    // How much of a file is wrong varies with the moment; the file is the problem.
    let key = if run_failed {
        problem.to_owned()
    } else if only_leftovers(judgement) {
        "left over".to_owned()
    } else {
        let diff = &judgement.diff;
        diff.changed.first().map(|(path, _)| path).or(diff.missing.first()).cloned().unwrap_or_default()
    };
    Problem { key, summary, details, moments: vec![strike.at()], seen: Seen::default() }
}

/// The files as the kill left them.
struct AfterKill {
    tree: Tree,
    /// Paths that differ from the result of a normal run.
    wrong: BTreeSet<String>,
    /// Every path that may differ, with its copy.
    copies: BTreeMap<String, Option<PathBuf>>,
}

impl AfterKill {
    fn keep(ctx: &Context, strike: &Strike) -> Result<Self> {
        let baseline = ctx.baseline;
        let tree = ctx.tree(&strike.sandbox)?;
        let diff = tree.diff(&strike.sandbox, &baseline.after, &baseline.reference, &baseline.volatile);
        // Missing files are what an unfinished run looks like; they are not listed.
        let wrong: BTreeSet<String> =
            diff.changed.iter().map(|(path, _)| path).chain(&diff.extra).cloned().collect();
        let copies = wrong
            .iter()
            .chain(&baseline.writes)
            .map(|path| (path.clone(), evidence::save(ctx, &strike.sandbox.work, path)))
            .collect();
        Ok(AfterKill { tree, wrong, copies })
    }

    fn seen(self, ctx: &Context, strike: &Strike, rerun: &Finished, judgement: &Judgement) -> Seen {
        let mut paths = self.wrong.clone();
        paths.extend(evidence::affected(&judgement.diff).cloned());
        let file = |path: String| {
            let intact = evidence::save(ctx, &ctx.baseline.reference.work, &path);
            let broken = match self.copies.get(&path) {
                Some(copy) => copy.clone(),
                // Not copied, so the kill left it as a normal run does.
                None => self.tree.entries.get(&path).and(intact.clone()),
            };
            let after_rerun = evidence::save(ctx, &strike.sandbox.work, &path);
            Saved { path, broken, after_rerun, intact }
        };
        let next = format!("the next run, which {}", crate::context::describe_exit(rerun.exit));
        Seen {
            moment: Some(strike.millis()),
            runs: vec![Run::new("the killed run", &strike.run), Run::new(next, rerun)],
            files: paths.into_iter().take(20).map(file).collect(),
        }
    }
}
