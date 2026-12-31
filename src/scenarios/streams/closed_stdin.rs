use crate::context::{Context, describe_exit};
use crate::error::Result;
use crate::model::{Group, Severity, Verdict};
use crate::runner::{Exit, Stdin};
use crate::scenario::{Info, Outcome, Scenario};
use crate::scenarios::paths::{compare, confirmed_output, evidence, said_something};

/// Standard input does not exist, as under some service managers.
pub struct ClosedStdin;

const ID: &str = "stdin-closed";

impl Scenario for ClosedStdin {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "Standard input is closed",
            group: Group::Streams,
            severity: Severity::Minor,
            about: "Starts the command without standard input; it should work or say why it cannot.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let sandbox = ctx.sandbox()?;
        let mut spec = ctx.spec(&sandbox)?;
        spec.stdin = Stdin::Closed;
        let run = ctx.run(&spec)?;
        let judgement = ctx.judge(&sandbox, &run)?;
        let output = confirmed_output(ctx, &sandbox, &run, || {
            let sandbox = ctx.sandbox()?;
            let mut spec = ctx.spec(&sandbox)?;
            spec.stdin = Stdin::Closed;
            let run = ctx.run(&spec)?;
            Ok((sandbox, run))
        })?;
        ctx.discard(&sandbox);

        let died = judgement.crash.is_some() || !matches!(run.exit, Exit::Code(_));
        // Without its input the command has to give another result, or none.
        if ctx.options().stdin.is_some() && !died {
            let ending = describe_exit(run.exit);
            return Ok(Outcome::pass(format!(
                "neither crashes nor hangs without its input ({ending}); the result is not judged"
            )));
        }
        let (problem, only_output) = match (judgement.problem(), output) {
            (Some(problem), _) => (problem, false),
            (None, Some(change)) => (change, true),
            (None, None) => return Ok(Outcome::pass("same result without standard input")),
        };
        let refused = !died && !judgement.exit_ok;
        if refused && said_something(&run) {
            return Ok(Outcome::pass(format!("refuses with a message ({})", describe_exit(run.exit))));
        }
        let mut details = evidence(&judgement, &run);
        if cfg!(unix) && !judgement.diff.is_empty() {
            details.push("the first file that is opened gets the number of standard input, 0".to_owned());
        }
        let finding = ctx.finding(ID, &[], format!("without standard input: {problem}"), details);
        Ok(if refused {
            Outcome::warn("refuses to work without standard input, but does not say why", vec![finding])
        } else if only_output || compare(&judgement) == Verdict::Warn {
            Outcome::warn("output differs without standard input", vec![finding])
        } else {
            Outcome::fail("does not cope with a closed standard input", vec![finding])
        })
    }
}
