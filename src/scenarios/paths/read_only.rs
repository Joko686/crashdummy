//! The command in a directory it may not write to.

use super::lock::{Lock, writable};
use super::{evidence, said_something};
use crate::context::{Context, Judgement, describe_exit};
use crate::error::Result;
use crate::model::{Group, Severity};
use crate::runner::{Exit, Finished};
use crate::scenario::{Info, Outcome, Scenario};

pub(super) struct ReadOnly;

const ID: &str = "read-only";

impl Scenario for ReadOnly {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "Read-only directory",
            group: Group::Paths,
            severity: Severity::Major,
            about: "Forbids writing to the directory; the command should still work or say why it cannot.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let sandbox = ctx.sandbox()?;
        let spec = ctx.spec(&sandbox)?;
        let lock = Lock::new(&sandbox.work)?;
        if writable(&sandbox.work) {
            return Ok(Outcome::skip(
                "writing still works after write permission was removed (running as root or \
                 administrator, or a file system without permissions)",
            ));
        }
        let run = ctx.run(&spec)?;
        // Before judging, since `--verify` may need to write.
        drop(lock);
        let judgement = ctx.judge(&sandbox, &run)?;
        ctx.discard(&sandbox);

        // With `--ignore` the command may well write files that the baseline does not list.
        let writes = !ctx.baseline.writes.is_empty() || !ctx.options().ignore.is_empty();
        Ok(match assess(writes, &judgement, &run) {
            Ok(summary) => Outcome::pass(summary),
            Err(problem) => {
                let finding =
                    ctx.finding(ID, &[], format!("read-only: {problem}"), evidence(&judgement, &run));
                Outcome::fail(problem, vec![finding])
            }
        })
    }
}

/// `Ok` is what the command did right, `Err` what it did wrong.
fn assess(writes: bool, judgement: &Judgement, run: &Finished) -> std::result::Result<String, String> {
    if let Some(crash) = &judgement.crash {
        return Err(crash.clone());
    }
    let complete = judgement.diff.is_empty() && judgement.verify.is_none();
    if complete && (judgement.exit_ok || run.exit == Exit::Code(0)) {
        return Ok("works although the directory is read-only".to_owned());
    }
    match run.exit {
        // With `--expect-exit`, success has another number.
        Exit::Code(code) if code == 0 || judgement.exit_ok => {
            Err("reports success although its files are missing or outdated".to_owned())
        }
        Exit::Code(_) if !writes => Err(format!(
            "{}, although a normal run writes nothing into the directory",
            describe_exit(run.exit)
        )),
        Exit::Code(_) if said_something(run) => {
            Ok(format!("refuses with a message and {}", describe_exit(run.exit).replace("exited with ", "")))
        }
        Exit::Code(_) => Err(format!("{} without any message", describe_exit(run.exit))),
        other => Err(describe_exit(other)),
    }
}
