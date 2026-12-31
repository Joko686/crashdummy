//! Several runs, each with a few variables set, all compared with the baseline.

use crate::context::Context;
use crate::error::Result;
use crate::model::{Finding, Verdict};
use crate::scenario::Outcome;
use crate::scenarios::paths::{compare, evidence};

/// The variables of one run.
pub(super) type Settings = Vec<(&'static str, String)>;

/// Failing or crashing is a failure; other file content is a warning, since dates and
/// numbers may be meant to follow these settings.
pub(super) fn run_each(ctx: &Context, id: &str, runs: &[Settings], tested: &str) -> Result<Outcome> {
    let mut findings: Vec<Finding> = Vec::new();
    let mut worst = Verdict::Pass;
    for settings in runs {
        let sandbox = ctx.sandbox()?;
        let mut spec = ctx.spec(&sandbox)?;
        for (name, value) in settings {
            spec.env.set(name, value);
        }
        let run = ctx.run(&spec)?;
        let judgement = ctx.judge(&sandbox, &run)?;
        ctx.discard(&sandbox);

        let Some(problem) = judgement.problem() else { continue };
        let verdict = compare(&judgement);
        let assignments: Vec<String> = settings.iter().map(|(n, v)| format!("{n}={v}")).collect();
        let mut details = evidence(&judgement, &run);
        details.push(format!("set: {}", assignments.join(" ")));
        let first = &assignments[0];
        let finding = ctx.finding(id, &[], format!("with {first}: {problem}"), details);
        // The worst finding comes first.
        if verdict == Verdict::Fail {
            findings.insert(0, finding);
            worst = Verdict::Fail;
        } else {
            findings.push(finding);
            if worst == Verdict::Pass {
                worst = Verdict::Warn;
            }
        }
    }
    Ok(match worst {
        Verdict::Fail => Outcome::fail(format!("fails with {tested}"), findings),
        Verdict::Warn => Outcome::warn(format!("output differs with {tested}"), findings),
        _ => Outcome::pass(format!("same result with {tested}")),
    })
}
