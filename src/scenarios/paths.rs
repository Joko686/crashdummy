//! Running the command from unusual directories.

mod lock;
mod long;
mod moved;
mod read_only;

use crate::context::{Context, Judgement};
use crate::error::Result;
use crate::model::Verdict;
use crate::runner::Finished;
use crate::sandbox::Sandbox;
use crate::scenario::Scenario;
use crate::tree::Change;

pub(super) const SCENARIOS: &[&dyn Scenario] =
    &[&moved::Spaces, &moved::Unicode, &long::LongPath, &read_only::ReadOnly];

/// The rule for a run that only had different surroundings: lost work is a failure,
/// different content may be intended.
pub(super) fn compare(judgement: &Judgement) -> Verdict {
    let lost = !judgement.diff.missing.is_empty()
        || judgement.diff.changed.iter().any(|(_, change)| !matches!(change, Change::Content { .. }));
    if !judgement.exit_ok || judgement.crash.is_some() || judgement.verify.is_some() || lost {
        Verdict::Fail
    } else if judgement.diff.is_empty() {
        Verdict::Pass
    } else {
        Verdict::Warn
    }
}

/// What is different about stdout, if a second run under the same conditions agrees. A
/// single one proves little, as the output may contain times.
pub(super) fn confirmed_output(
    ctx: &Context,
    sandbox: &Sandbox,
    run: &Finished,
    again: impl FnOnce() -> Result<(Sandbox, Finished)>,
) -> Result<Option<String>> {
    let Some(change) = ctx.stdout_change(sandbox, run) else { return Ok(None) };
    let (sandbox, run) = again()?;
    let second = ctx.stdout_change(&sandbox, &run);
    ctx.discard(&sandbox);
    Ok(second.filter(|second| *second == change))
}

/// The first differences and the end of stderr, for a finding.
pub(super) fn evidence(judgement: &Judgement, run: &Finished) -> Vec<String> {
    let mut details = judgement.diff.lines();
    details.truncate(5);
    details.extend(crate::crash::stderr_tail(run, 3));
    details
}

/// Did the command print anything at all?
pub(super) fn said_something(run: &Finished) -> bool {
    [&run.stderr, &run.stdout].iter().any(|out| out.iter().any(|byte| !byte.is_ascii_whitespace()))
}
