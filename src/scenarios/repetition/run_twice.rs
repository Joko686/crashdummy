use crate::context::Context;
use crate::crash;
use crate::error::Result;
use crate::evidence::{self, Run, Seen};
use crate::model::{Group, Severity};
use crate::scenario::{Info, Outcome, Scenario};

/// Runs the command again on its own result.
pub struct RunTwice;

const ID: &str = "run-twice";

impl Scenario for RunTwice {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "Run twice in a row",
            group: Group::Repetition,
            severity: Severity::Major,
            about: "Runs the command again in the same directory; it should succeed and change nothing.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let sandbox = ctx.sandbox()?;
        let spec = ctx.spec(&sandbox)?;
        let first = ctx.run(&spec)?;
        let second = ctx.run(&spec)?;
        let judgement = ctx.judge(&sandbox, &second)?;
        let seen = (evidence::wanted(ctx) && !judgement.is_clean()).then(|| Seen {
            moment: None,
            runs: vec![Run::new("the first run", &first), Run::new("the second run", &second)],
            files: evidence::files(ctx, &sandbox.work, &judgement.diff),
        });
        ctx.discard(&sandbox);

        let Some(problem) = judgement.problem() else {
            return Ok(Outcome::pass("second run gives the same result"));
        };
        let mut details = judgement.diff.lines();
        details.truncate(5);
        details.extend(crash::stderr_tail(&second, 3));
        let mut finding = ctx.finding(ID, &[], format!("second run: {problem}"), details);
        if let (Some(evidence), Some(seen)) = (&mut finding.evidence, seen) {
            evidence.seen = seen;
        }
        // Appending to a log or keeping a history can be intended; failing is not.
        let only_files = judgement.exit_ok && judgement.crash.is_none() && judgement.verify.is_none();
        Ok(if only_files {
            Outcome::warn("second run changes the result", vec![finding])
        } else {
            Outcome::fail("second run fails", vec![finding])
        })
    }
}
