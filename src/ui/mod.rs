//! Everything the user sees. [`layout`] turns a [`Report`] into lines of styled spans;
//! the terminal and the SVG image are two renderings of those lines. The HTML page and
//! the badge are built from the report directly.
//!
//! Text that comes from the tested command is untrusted. It passes [`text::clean`]
//! before it is laid out, and is escaped where it enters HTML or SVG.

pub mod badge;
pub mod events;
pub mod files;
pub mod html;
pub mod layout;
mod marker;
pub mod progress;
pub mod svg;
pub mod terminal;
pub mod text;

use crate::model::Report;

/// `14 passed, 1 warning, 2 failed, 1 skipped`, without the parts that are zero.
pub(crate) fn counts(report: &Report) -> String {
    use crate::model::Verdict;
    let count = |verdict| report.checks.iter().filter(|c| c.verdict == verdict).count();
    let warnings = count(Verdict::Warn);
    [
        (count(Verdict::Pass), "passed"),
        (warnings, if warnings == 1 { "warning" } else { "warnings" }),
        (count(Verdict::Fail), "failed"),
        (count(Verdict::Skip), "skipped"),
    ]
    .into_iter()
    .filter(|(number, _)| *number > 0)
    .map(|(number, word)| format!("{number} {word}"))
    .collect::<Vec<_>>()
    .join(", ")
}

/// `3.5 of 5 stars: 14 passed, 2 failed`, or why there are no stars.
pub(crate) fn verdict(report: &Report) -> String {
    match (&report.rating, &report.baseline.problem) {
        (Some(rating), _) => format!("{:.1} of 5 stars: {}", rating.stars, counts(report)),
        (None, Some(problem)) => format!("not rated: {problem}"),
        (None, None) => "not rated".to_owned(),
    }
}

/// `936 ms, exit code 0, changes 1 file`
pub(crate) fn baseline(report: &Report) -> String {
    let baseline = &report.baseline;
    if let Some(sign) = &baseline.ready {
        return format!("ready after {} ({})", duration(baseline.duration_ms), text::clean(sign));
    }
    let mut parts = vec![duration(baseline.duration_ms)];
    if let Some(code) = baseline.exit_code {
        parts.push(format!("exit code {code}"));
    }
    parts.push(match baseline.writes {
        0 => "changes no files".to_owned(),
        1 => "changes 1 file".to_owned(),
        n => format!("changes {n} files"),
    });
    parts.join(", ")
}

/// `936 ms`, `12.4 s`, `3 min 20 s`
pub(crate) fn duration(millis: u64) -> String {
    match millis {
        0..1000 => format!("{millis} ms"),
        1000..60_000 => format!("{:.1} s", millis as f64 / 1000.0),
        _ => format!("{} min {} s", millis / 60_000, millis % 60_000 / 1000),
    }
}

#[cfg(test)]
pub(crate) mod sample {
    //! A hand-built report for the tests of all renderers.

    use crate::model::*;
    use crate::rating::rate;

    pub fn check(id: &'static str, group: Group, severity: Severity, verdict: Verdict) -> CheckReport {
        let finding = Finding {
            summary: "killed after 993 ms: package.json is empty instead of 49 bytes long".into(),
            details: vec!["seen in 1 of 10 kills".into()],
            reproduce: format!("crashdummy --only {id} -- tool \"a & b\""),
            folder: None,
            evidence: None,
        };
        let bad = matches!(verdict, Verdict::Warn | Verdict::Fail);
        CheckReport {
            id,
            title: "Killed: no torn files",
            group,
            severity,
            verdict,
            summary: "killed 10 times, and this is a summary that is long enough to need more than one line"
                .into(),
            findings: if bad { vec![finding] } else { Vec::new() },
            runs: 10,
            duration_ms: 1234,
        }
    }

    pub fn report() -> Report {
        let checks = vec![
            check("kill-torn", Group::Interruption, Severity::Critical, Verdict::Fail),
            check("run-twice", Group::Repetition, Severity::Major, Verdict::Pass),
            check("path-spaces", Group::Paths, Severity::Major, Verdict::Pass),
            check("path-unicode", Group::Paths, Severity::Major, Verdict::Warn),
            check("read-only", Group::Paths, Severity::Major, Verdict::Skip),
            check("locale", Group::Environment, Severity::Minor, Verdict::Pass),
        ];
        Report {
            schema: SCHEMA,
            version: "0.0.0",
            command: vec!["tool".into(), "<script>alert(1)</script>".into(), "\u{1b}[31mred".into()],
            platform: "test-x86_64".into(),
            baseline: BaselineReport {
                runs: 3,
                duration_ms: 936,
                exit_code: Some(0),
                ready: None,
                writes: 1,
                stdout_stable: true,
                problem: None,
            },
            rating: rate(&checks),
            checks,
            notes: vec!["a note".into()],
            bundle: None,
            runs: 61,
            duration_ms: 61_000,
        }
    }

    pub fn unrated() -> Report {
        let mut report = report();
        report.checks.clear();
        report.rating = None;
        report.baseline.problem = Some("a normal run exited with code 7, expected code 0".into());
        report
    }
}
