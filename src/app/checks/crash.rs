//! Two checks for one series of kills: does the app start again, and is everything there?

use super::Check;
use crate::app::Normal;
use crate::app::bench::Bench;
use crate::app::strike::{Attempt, Strikes};
use crate::error::Result;
use crate::model::{Group, Severity};
use crate::problems::{Problem, Problems};
use crate::scenario::{Info, Outcome};

pub struct Restarts;

pub struct KeepsData;

const RESTART: &str = "app-restart";
const DATA: &str = "app-data";

impl Check for Restarts {
    fn info(&self) -> Info {
        Info {
            id: RESTART,
            title: "Killed: starts again",
            group: Group::App,
            severity: Severity::Critical,
            about: "Kills the app while it starts, is used and stops; it should start again without help.",
        }
    }

    fn run(&self, bench: &Bench, normal: &Normal) -> Result<Outcome> {
        let strikes = normal.strikes(bench)?;
        if strikes.attempts.is_empty() {
            return Ok(Outcome::skip(nothing_killed(strikes)));
        }
        let (mut lasting, mut passing) = (Problems::default(), Problems::default());
        for attempt in &strikes.attempts {
            let Some(problem) = &attempt.restart else { continue };
            let mut details = attempt.stderr.clone();
            details.extend(attempt.caution());
            if attempt.recovered {
                details.push("the start after that one worked".to_owned());
            }
            let shown = Problem {
                key: problem.clone(),
                summary: format!("{}: at the next start, the app {problem}", attempt.when()),
                details,
                moments: vec![attempt.at()],
                seen: attempt.seen(None),
            };
            if attempt.recovered { &mut passing } else { &mut lasting }.attempt(vec![shown]);
        }
        let of = kills(strikes.attempts.len());
        let (bad, mild) = (lasting.attempts(), passing.attempts());
        let mut findings = lasting.findings(bench.options, RESTART, &of);
        findings.extend(passing.findings(bench.options, RESTART, &of));
        Ok(match (bad, mild) {
            (0, 0) => Outcome::pass(format!("{}, and started again every time", strikes.text())),
            (0, _) => {
                Outcome::warn(format!("after {mild} of {of} it only started at the second attempt"), findings)
            }
            _ => Outcome::fail(format!("after {bad} of {of} it did not start any more"), findings),
        })
    }
}

impl Check for KeepsData {
    fn info(&self) -> Info {
        Info {
            id: DATA,
            title: "Killed: keeps its data",
            group: Group::App,
            severity: Severity::Critical,
            about: "After the same kills and the next start, settings and files should be complete and readable.",
        }
    }

    fn run(&self, bench: &Bench, normal: &Normal) -> Result<Outcome> {
        if normal.expected.is_empty() {
            return Ok(Outcome::skip(
                "it writes no files that stay the same, so there is nothing to lose; --use can make it save something",
            ));
        }
        let strikes = normal.strikes(bench)?;
        let judged: Vec<&Attempt> = strikes.attempts.iter().filter(|attempt| attempt.judged).collect();
        if judged.is_empty() {
            return Ok(Outcome::skip(if strikes.attempts.is_empty() {
                nothing_killed(strikes)
            } else {
                "it never got as far as a normal end after a kill".to_owned()
            }));
        }
        let (mut serious, mut slight) = (Problems::default(), Problems::default());
        for attempt in &judged {
            let (bad, odd): (Vec<_>, Vec<_>) = attempt.damages.iter().partition(|damage| damage.serious);
            let problem = |damage: &crate::app::facts::Damage| Problem {
                key: damage.path.clone(),
                summary: format!("{}, then started again: {} {}", attempt.when(), damage.path, damage.what),
                details: attempt.caution().into_iter().collect(),
                moments: vec![attempt.at()],
                seen: attempt.seen(Some(&damage.path)),
            };
            serious.attempt(bad.into_iter().map(problem).collect());
            slight.attempt(odd.into_iter().map(problem).collect());
        }
        let of = kills(judged.len());
        let (bad, odd) = (serious.attempts(), slight.attempts());
        let mut findings = serious.findings(bench.options, DATA, &of);
        findings.extend(slight.findings(bench.options, DATA, &of));
        Ok(match (bad, odd) {
            (0, 0) => {
                let untouched = if normal.writes() { "" } else { "; the app itself saved nothing" };
                Outcome::pass(format!("{} intact after {of}{untouched}", normal.expected.text()))
            }
            (0, _) => Outcome::warn(format!("some entries were lost after {odd} of {of}"), findings),
            _ => Outcome::fail(format!("settings or files were lost after {bad} of {of}"), findings),
        })
    }
}

fn nothing_killed(strikes: &Strikes) -> String {
    if strikes.trouble > 0 {
        "it did not get ready again like in the first runs, so it could not be killed in time".to_owned()
    } else {
        "it ended before it could be killed".to_owned()
    }
}

/// `11 kills`
fn kills(count: usize) -> String {
    if count == 1 { "1 kill".to_owned() } else { format!("{count} kills") }
}
