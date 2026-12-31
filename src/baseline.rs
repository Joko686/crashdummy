//! Finds out what a normal run looks like, and whether there is such a thing.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use crate::context::{Lab, describe_exit};
use crate::crash;
use crate::error::Result;
use crate::model::BaselineReport;
use crate::runner::{CAPTURE_LIMIT, Exit};
use crate::sandbox::Sandbox;
use crate::tree::{Normaliser, Tree};

const RUNS: u32 = 3;

/// The last baseline run starts at least this long after the first, so that a clock
/// value with a resolution of one second shows up as a difference.
const SPREAD: Duration = Duration::from_millis(1100);

#[derive(Debug)]
pub struct Baseline {
    /// Median duration of a run.
    pub duration: Duration,
    pub exit_code: i32,
    /// A normal run already ends like a crash, with `--expect-exit`.
    pub crashes: bool,
    /// The files before any run.
    pub before: Tree,
    /// The files after a clean run.
    pub after: Tree,
    /// Paths in `after` that the command created or changed.
    pub writes: Vec<String>,
    /// The sandbox `after` was read from; it stays on disk for content comparisons.
    pub reference: Sandbox,
    /// Files that differ between clean runs. Only possible together with `--verify`,
    /// which then judges them; comparisons leave them out.
    pub volatile: BTreeSet<String>,
    /// Normalised stdout of a clean run, if it is the same every time.
    pub stdout: Option<Vec<u8>>,
}

/// The report always exists; the baseline only if the command can be rated.
pub struct Measured {
    pub report: BaselineReport,
    pub baseline: Option<Baseline>,
    pub notes: Vec<String>,
}

pub fn measure(lab: &Lab) -> Result<Measured> {
    let mut report = BaselineReport::default();
    let mut notes = Vec::new();
    let mut runs = Vec::new();
    let mut crashes = false;
    let mut cut = false;
    let first_start = Instant::now();

    for number in 1..=RUNS {
        if number == RUNS {
            pause_until(first_start + SPREAD)?;
        }
        let sandbox = lab.space.sandbox()?;
        let before = lab.tree(&sandbox)?;
        let run = lab.run(&lab.spec(&sandbox)?)?;
        report.runs = number;
        report.duration_ms = run.duration.as_millis() as u64;
        if let Exit::Code(code) = run.exit {
            report.exit_code = Some(code);
        }
        if run.exit != Exit::Code(lab.options.expect_exit) {
            let mut problem = format!("a normal run {}", describe_exit(run.exit));
            if run.exit == Exit::TimedOut {
                problem += &format!(" ({} s; see --timeout)", lab.options.timeout.as_secs());
            } else {
                problem += &format!(", expected code {}", lab.options.expect_exit);
            }
            if number > 1 {
                problem += &format!(" (run {number} of {RUNS}; earlier runs were fine)");
            }
            notes.extend(crash::stderr_tail(&run, 5));
            report.problem = Some(problem);
            return Ok(Measured { report, baseline: None, notes });
        }
        crashes |= crash::signature(&run).is_some();
        let after = lab.tree(&sandbox)?;
        if let Some(complaint) = lab.verify(&sandbox)? {
            report.problem = Some(format!("after a normal run, the {complaint}"));
            return Ok(Measured { report, baseline: None, notes });
        }
        cut |= run.stdout.len() >= CAPTURE_LIMIT;
        let stdout = Normaliser::new(&sandbox).apply(&run.stdout);
        runs.push((sandbox, before, after, stdout, run.duration));
    }

    let mut durations: Vec<Duration> = runs.iter().map(|r| r.4).collect();
    durations.sort();
    let duration = durations[durations.len() / 2];
    report.duration_ms = duration.as_millis() as u64;
    report.stdout_stable = runs.iter().all(|r| r.3 == runs[0].3);

    let mut volatile = BTreeSet::new();
    for (sandbox, _, after, _, _) in &runs[1..] {
        let diff = after.diff(sandbox, &runs[0].2, &runs[0].0, &BTreeSet::new());
        volatile.extend(diff.changed.into_iter().map(|(path, _)| path));
        volatile.extend(diff.missing);
        volatile.extend(diff.extra);
    }

    let (reference, before, after, stdout, _) = runs.swap_remove(0);
    for (sandbox, ..) in &runs {
        lab.space.discard(sandbox);
    }
    let writes: Vec<String> = after
        .changed_since(&before)
        .into_iter()
        .chain(before.entries.keys().filter(|p| !after.entries.contains_key(*p)).cloned())
        .collect();
    report.writes = writes.len();

    if !volatile.is_empty() {
        let shown: Vec<&str> = volatile.iter().take(5).map(String::as_str).collect();
        let more = volatile.len().saturating_sub(shown.len());
        let mut list = shown.join(", ");
        if more > 0 {
            list += &format!(" and {more} more");
        }
        if lab.options.verify.is_none() {
            report.problem = Some(format!("not deterministic: identical runs left different files ({list})"));
            notes.push(
                "leave such files out with --ignore <pattern>, or say what counts as correct with --verify <command>"
                    .to_owned(),
            );
            return Ok(Measured { report, baseline: None, notes });
        }
        notes.push(format!("files that differ between normal runs are judged only by --verify: {list}"));
    }

    if !report.stdout_stable && lab.options.verify.is_none() {
        notes.push("stdout differs between normal runs, so it is not compared".to_owned());
    }

    let baseline = Baseline {
        duration,
        exit_code: lab.options.expect_exit,
        crashes,
        before,
        after,
        writes,
        reference,
        volatile,
        // Of more than that, only the beginning is known.
        stdout: (report.stdout_stable && !cut).then_some(stdout),
    };
    Ok(Measured { report, baseline: Some(baseline), notes })
}

fn pause_until(moment: Instant) -> Result<()> {
    while let Some(left) = moment.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
        if crate::interrupt::requested() {
            return Err(crate::Error::Interrupted);
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
    Ok(())
}
