use std::time::Duration;

use crate::context::{Context, describe_exit, human};
use crate::crash;
use crate::error::Result;
use crate::evidence::{self, Run, Seen};
use crate::model::{Finding, Group, Severity};
use crate::runner::{Exit, Finished};
use crate::sandbox::Sandbox;
use crate::scenario::{Info, Outcome, Scenario};
use crate::scenarios::interruption::accepted::Accepted;
use crate::scenarios::interruption::problems::{Problem, Problems};

/// Starts the command twice at the same time in the same directory.
pub struct DoubleStart;

const ID: &str = "double-start";

/// How much later the second instance starts in each round, as a share of a normal run.
const OFFSETS: [f64; 6] = [0.0, 0.0, 0.0, 0.05, 0.15, 0.4];
/// Keeps rounds with long commands responsive.
const LONGEST_OFFSET: Duration = Duration::from_secs(1);

struct Round {
    first: Finished,
    second: Finished,
    /// The first instance was still running when the second had been started.
    overlapped: bool,
}

struct Trouble {
    problem: Problem,
    /// Questionable, but nothing is broken.
    mild: bool,
}

impl Trouble {
    fn new(key: &str, what: &str, details: Vec<String>, mild: bool) -> Self {
        let summary = format!("two instances at once: {what}");
        let seen = Seen::default();
        Trouble {
            problem: Problem { key: key.to_owned(), summary, details, moments: Vec::new(), seen },
            mild,
        }
    }
}

impl Scenario for DoubleStart {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "Two at the same time",
            group: Group::Repetition,
            severity: Severity::Major,
            about: "Starts two instances at once; both should succeed, or one should refuse with a message.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let accepted = Accepted::default();
        let mut failures = Problems::default();
        let mut doubts = Problems::default();
        let (mut rounds, mut refused) = (0, 0);
        for share in OFFSETS {
            let sandbox = ctx.sandbox()?;
            let round = play(ctx, &sandbox, ctx.baseline.duration.mul_f64(share).min(LONGEST_OFFSET))?;
            if !round.overlapped {
                ctx.discard(&sandbox);
                continue;
            }
            rounds += 1;
            let normal = Exit::Code(ctx.baseline.exit_code);
            refused += usize::from((round.first.exit == normal) != (round.second.exit == normal));
            let hung = [&round.first, &round.second].iter().any(|run| run.exit == Exit::TimedOut);
            if let Some(Trouble { mut problem, mild }) = examine(ctx, &accepted, &sandbox, &round)? {
                if evidence::wanted(ctx) {
                    problem.seen = seen(ctx, &accepted, &sandbox, &round)?;
                }
                if mild { doubts.attempt(vec![problem]) } else { failures.attempt(vec![problem]) }
            }
            ctx.discard(&sandbox);
            // Waiting for one more hanging round would not tell anything new.
            if failures.is_clear() || hung {
                break;
            }
        }
        accepted.discard(ctx);

        let of = if rounds == 1 { "1 round".to_owned() } else { format!("{rounds} rounds") };
        Ok(if rounds == 0 {
            Outcome::skip(format!(
                "the command ended before a second one could start, it takes {}",
                human(ctx.baseline.duration)
            ))
        } else if !failures.is_empty() {
            let bad = failures.attempts();
            Outcome::fail(
                format!("{bad} of {of} with two instances went wrong"),
                racy(ctx, failures, bad, rounds, &of),
            )
        } else if !doubts.is_empty() {
            let bad = doubts.attempts();
            Outcome::warn(
                format!("{bad} of {of} with two instances look questionable"),
                racy(ctx, doubts, bad, rounds, &of),
            )
        } else if refused == 0 {
            Outcome::pass(format!("both instances succeeded in {of}, the files are right"))
        } else if refused == rounds {
            Outcome::pass(format!("one instance refused with a message in {of}, the files are right"))
        } else {
            Outcome::pass(format!("one instance refused in {refused} of {of}, the files are right"))
        })
    }
}

/// The findings, with a warning if not every round went wrong.
fn racy(ctx: &Context, problems: Problems, bad: usize, rounds: usize, of: &str) -> Vec<Finding> {
    let mut findings = problems.findings(ctx, ID, of);
    if bad < rounds {
        for finding in &mut findings {
            finding.details.push("this depends on timing; a rerun may need more than one try".to_owned());
        }
    }
    findings
}

fn play(ctx: &Context, sandbox: &Sandbox, offset: Duration) -> Result<Round> {
    let spec = ctx.spec(sandbox)?;
    let first = ctx.spawn(&spec)?;
    std::thread::sleep(offset);
    let second = ctx.spawn(&spec)?;
    // The question is asked only if the first one has not ended by now.
    let mut overlapped = false;
    let first = first.wait_or_kill_when(|_| {
        overlapped = true;
        false
    })?;
    Ok(Round { first, second: second.wait()?, overlapped })
}

/// For `--bundle`: both outputs and the files that are not as they should be.
fn seen(ctx: &Context, accepted: &Accepted, sandbox: &Sandbox, round: &Round) -> Result<Seen> {
    let normal = Exit::Code(ctx.baseline.exit_code);
    let winner = if round.first.exit == normal { &round.first } else { &round.second };
    let diff = accepted.judge(ctx, sandbox, winner)?.diff;
    let run =
        |name: &str, run: &Finished| Run::new(format!("{name}, which {}", describe_exit(run.exit)), run);
    Ok(Seen {
        moment: None,
        runs: vec![run("the first instance", &round.first), run("the second instance", &round.second)],
        files: evidence::files(ctx, &sandbox.work, &diff),
    })
}

fn examine(ctx: &Context, accepted: &Accepted, sandbox: &Sandbox, round: &Round) -> Result<Option<Trouble>> {
    let runs = [&round.first, &round.second];
    let trouble =
        |key: &str, what: String, details: Vec<String>| Ok(Some(Trouble::new(key, &what, details, false)));
    if let Some(run) = runs.iter().find(|run| run.exit == Exit::TimedOut) {
        return trouble("hang", format!("one {}", describe_exit(run.exit)), crash::stderr_tail(run, 3));
    }
    for run in runs {
        if let Some(sign) = ctx.crash(run) {
            return trouble("crash", format!("one {sign}"), crash::stderr_tail(run, 3));
        }
        if matches!(run.exit, Exit::Signal(_)) {
            return trouble("signal", format!("one {}", describe_exit(run.exit)), crash::stderr_tail(run, 3));
        }
    }
    let normal = Exit::Code(ctx.baseline.exit_code);
    let succeeded = runs.iter().filter(|run| run.exit == normal).count();
    if succeeded == 0 {
        let mut details = crash::stderr_tail(&round.first, 2);
        details.extend(crash::stderr_tail(&round.second, 2));
        return trouble(
            "both fail",
            format!("both failed, one {}", describe_exit(round.first.exit)),
            details,
        );
    }

    let winner = if round.first.exit == normal { &round.first } else { &round.second };
    let judgement = accepted.judge(ctx, sandbox, winner)?;
    let diff = &judgement.diff;
    let lines = diff.lines();
    let rest = || lines.iter().skip(1).take(4).cloned().collect::<Vec<_>>();
    if let Some(complaint) = &judgement.verify {
        return trouble("verify", complaint.clone(), lines.iter().take(5).cloned().collect());
    }
    if !diff.only_extra() {
        let path = diff.changed.first().map(|(path, _)| path).or(diff.missing.first());
        let key = path.cloned().unwrap_or_default();
        return trouble(&key, diff.headline().unwrap_or_default(), rest());
    }
    if let Some(headline) = diff.headline() {
        return Ok(Some(Trouble::new("left over", &headline, rest(), true)));
    }
    let silent = |run: &&&Finished| {
        run.exit != normal && [&run.stdout, &run.stderr].iter().all(|text| text.trim_ascii().is_empty())
    };
    Ok(runs.iter().find(silent).map(|run| {
        Trouble::new(
            "silent",
            &format!("one {} without any message", describe_exit(run.exit)),
            Vec::new(),
            true,
        )
    }))
}
