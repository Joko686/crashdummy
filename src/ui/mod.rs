//! Renders the report. Plain text for now; the full terminal view, HTML, SVG and badge
//! are built on top of the same [`Report`].

use std::fmt::Write as _;
use std::io::Write as _;

use crate::engine::Observer;
use crate::model::{Report, Verdict};
use crate::scenario::{Info, Scenario};

/// Progress on stderr, used only when stderr is a terminal.
pub struct Progress;

impl Observer for Progress {
    fn check_started(&self, info: &Info, number: usize, total: usize) {
        let _ = writeln!(std::io::stderr(), "[{number}/{total}] {}", info.title);
    }
}

pub fn list(scenarios: &[&dyn Scenario]) -> String {
    let mut out = String::new();
    for info in scenarios.iter().map(|s| s.info()) {
        let _ = writeln!(out, "{:<14} {:<9} {}", info.id, info.severity.label(), info.about);
    }
    out
}

pub fn report(report: &Report) -> String {
    let mut out = String::new();
    for check in &report.checks {
        let _ = writeln!(out, "{}  {:<28}  {}", check.verdict.label(), check.title, check.summary);
        if check.verdict != Verdict::Skip {
            for finding in &check.findings {
                let _ = writeln!(out, "      {}", finding.summary);
                for detail in &finding.details {
                    let _ = writeln!(out, "        {detail}");
                }
                let _ = writeln!(out, "      $ {}", finding.reproduce);
            }
        }
    }
    match (&report.rating, &report.baseline.problem) {
        (Some(rating), _) => {
            let _ = writeln!(out, "{:.1} of 5 stars", rating.stars);
        }
        (None, Some(problem)) => {
            let _ = writeln!(out, "not rated: {problem}");
        }
        (None, None) => out.push_str("not rated\n"),
    }
    for note in &report.notes {
        let _ = writeln!(out, "note: {note}");
    }
    out
}
