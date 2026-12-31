use crate::context::{Context, Judgement, describe_exit};
use crate::crash;
use crate::error::Result;
use crate::model::{Group, Severity};
use crate::runner::{Exit, Finished, Stdout};
use crate::scenario::{Info, Outcome, Scenario};
use crate::scenarios::paths::evidence;

/// The reader of stdout goes away, as with `| head -1`.
pub struct ClosedStdout;

const ID: &str = "stdout-closed";

/// More than any system keeps in a pipe. A command that prints more than this cannot end
/// before it has noticed that the reader is gone.
const PIPE: usize = 128 * 1024;

impl Scenario for ClosedStdout {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "Reader of output goes away",
            group: Group::Streams,
            severity: Severity::Major,
            about: "Closes the reading end of stdout, like head; the command should end without a crash or hang.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let printed = match &ctx.baseline.stdout {
            Some(text) => text.len(),
            None => {
                let sandbox = ctx.sandbox()?;
                let run = ctx.run(&ctx.spec(&sandbox)?)?;
                ctx.discard(&sandbox);
                run.stdout.len()
            }
        };
        if printed == 0 {
            return Ok(Outcome::skip("prints nothing to stdout in a normal run"));
        }

        let mut findings = Vec::new();
        let mut endings = Vec::new();
        for (bytes, situation) in
            [(0, "nobody reads stdout"), (1, "the reader of stdout leaves after the first byte")]
        {
            let sandbox = ctx.sandbox()?;
            let mut spec = ctx.spec(&sandbox)?;
            spec.stdout = Stdout::CloseAfter(bytes);
            let run = ctx.run(&spec)?;
            let judgement = ctx.judge(&sandbox, &run)?;
            ctx.discard(&sandbox);
            match problem(&judgement, &run, ctx.baseline.exit_code) {
                None => endings.push(describe_exit(run.exit)),
                Some((problem, details)) => {
                    findings.push(ctx.finding(ID, &[], format!("{situation}: {problem}"), details));
                }
            }
            // A second hanging run would only cost time.
            if run.exit == Exit::TimedOut {
                break;
            }
        }
        if !findings.is_empty() {
            return Ok(Outcome::fail("does not cope with a reader that goes away", findings));
        }
        endings.dedup();
        let mut summary = format!(
            "ends in an orderly way without a reader ({})",
            endings.join(" or ").replace("or exited with ", "or ")
        );
        // Then everything may have fitted into the pipe before the reader left.
        if printed <= PIPE {
            summary += "; prints too little to be sure about one that leaves later";
        }
        Ok(Outcome::pass(summary))
    }
}

/// Ending early is fine, with any code and also through SIGPIPE. Claiming success without
/// the files is not.
fn problem(judgement: &Judgement, run: &Finished, normal: i32) -> Option<(String, Vec<String>)> {
    let stderr = crash::stderr_tail(run, 3);
    if let Some(crash) = &judgement.crash {
        return Some((crash.clone(), stderr));
    }
    match run.exit {
        Exit::Code(code) if code == 0 || code == normal => {
            let bad = judgement
                .verify
                .clone()
                .or_else(|| if judgement.diff.only_extra() { None } else { judgement.diff.headline() })?;
            Some((format!("reports success, but {bad}"), evidence(judgement, run)))
        }
        Exit::Code(_) => None,
        #[cfg(unix)]
        Exit::Signal(libc::SIGPIPE) => None,
        exit => Some((describe_exit(exit), stderr)),
    }
}
