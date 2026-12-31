//! The report as lines of styled spans, for a given width.

use super::text::{clean, width, wrap};
use super::{baseline, counts, duration};
use crate::model::{CheckReport, Group, Report, Severity, Verdict};
use crate::quote;
use crate::rating::group_score;
use crate::scenario::Scenario;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Plain,
    /// Secondary information.
    Dim,
    /// Titles and what should be found first.
    Strong,
    Good,
    Warn,
    Bad,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Span {
    Text(Role, String),
    /// Five stars, `0.0` to `5.0` filled. Takes nine columns.
    Stars(f32),
    /// A bar of so many columns, filled from `0.0` to `1.0`.
    Bar(f32, usize),
}

pub type Line = Vec<Span>;

#[derive(Debug, Clone, Copy)]
pub struct Shape {
    pub width: usize,
    /// Break long reproduce commands. Off in a terminal, where they are copied.
    pub wrap_commands: bool,
}

/// Below this width, summaries go under the title instead of next to it.
const NARROW: usize = 72;
const INDENT: usize = 2;

pub fn role(verdict: Verdict) -> Role {
    match verdict {
        Verdict::Pass => Role::Good,
        Verdict::Warn => Role::Warn,
        Verdict::Fail => Role::Bad,
        Verdict::Skip => Role::Dim,
    }
}

/// The colour of a score between 0 and 1.
pub fn grade(score: f32) -> Role {
    match score {
        s if s >= 0.9 => Role::Good,
        s if s >= 0.6 => Role::Warn,
        _ => Role::Bad,
    }
}

pub fn report(report: &Report, shape: Shape) -> Vec<Line> {
    let mut page = Page { lines: Vec::new(), shape };
    page.header(report);
    page.checks(report);
    page.findings(report);
    page.notes(report);
    page.result(report);
    page.lines
}

/// The table for `--list`.
pub fn list(scenarios: &[&dyn Scenario], shape: Shape) -> Vec<Line> {
    let mut page = Page { lines: Vec::new(), shape };
    let mut group = None;
    let column = scenarios.iter().map(|s| s.info().id.len()).max().unwrap_or(0);
    for info in scenarios.iter().map(|s| s.info()) {
        if group != Some(info.group) {
            if group.is_some() {
                page.blank();
            }
            page.heading(info.group.label());
            group = Some(info.group);
        }
        let start = vec![
            space(INDENT),
            text(Role::Strong, format!("{:<column$}  ", info.id)),
            text(Role::Dim, format!("{:<8}  ", info.severity.label())),
        ];
        page.hanging(start, Role::Plain, info.about);
    }
    page.lines
}

struct Page {
    lines: Vec<Line>,
    shape: Shape,
}

fn text(role: Role, content: impl Into<String>) -> Span {
    Span::Text(role, content.into())
}

fn space(columns: usize) -> Span {
    text(Role::Plain, " ".repeat(columns))
}

fn span_width(span: &Span) -> usize {
    match span {
        Span::Text(_, content) => width(content),
        Span::Stars(_) => 9,
        Span::Bar(_, columns) => *columns,
    }
}

impl Page {
    fn blank(&mut self) {
        self.lines.push(Vec::new());
    }

    fn heading(&mut self, title: &str) {
        self.lines.push(vec![text(Role::Strong, title)]);
    }

    /// Puts wrapped text behind `start`; further lines are indented to the same column,
    /// or, if that leaves too little room, start on a line of their own.
    fn hanging(&mut self, start: Line, role: Role, content: &str) {
        let used: usize = start.iter().map(span_width).sum();
        let below = self.shape.width < NARROW && used > 12;
        let column = if below { INDENT + 6 } else { used };
        let parts = wrap(content, self.shape.width.saturating_sub(column));
        let mut line = start;
        for (index, part) in parts.into_iter().enumerate() {
            if index > 0 || below {
                if !line.is_empty() {
                    self.lines.push(std::mem::take(&mut line));
                }
                line.push(space(column));
            }
            line.push(text(role, part));
            self.lines.push(std::mem::take(&mut line));
        }
    }

    fn header(&mut self, report: &Report) {
        let command = clean(&quote::line(&report.command));
        self.hanging(vec![text(Role::Dim, "$ ")], Role::Strong, &command);
        let facts = match report.baseline.problem {
            None => format!("normal run: {}", baseline(report)),
            Some(_) => format!("tried {}", times(report.baseline.runs)),
        };
        self.hanging(Vec::new(), Role::Dim, &facts);
    }

    fn checks(&mut self, report: &Report) {
        let column = report.checks.iter().map(|c| width(c.title)).max().unwrap_or(0);
        for group in Group::ALL {
            let mut members = report.checks.iter().filter(|c| c.group == group).peekable();
            if members.peek().is_none() {
                continue;
            }
            self.blank();
            self.heading(group.label());
            for check in members {
                let quiet = check.verdict == Verdict::Skip;
                let pad = column - width(check.title);
                let start = vec![
                    space(INDENT),
                    text(role(check.verdict), check.verdict.label()),
                    space(2),
                    text(if quiet { Role::Dim } else { Role::Plain }, check.title),
                    space(pad + 2),
                ];
                self.hanging(start, Role::Dim, &clean(&check.summary));
            }
        }
    }

    fn findings(&mut self, report: &Report) {
        let with_findings: Vec<&CheckReport> =
            report.checks.iter().filter(|c| !c.findings.is_empty()).collect();
        if with_findings.is_empty() {
            return;
        }
        self.blank();
        self.heading("Findings");
        for (index, check) in with_findings.iter().enumerate() {
            if index > 0 {
                self.blank();
            }
            self.lines.push(vec![
                space(INDENT),
                text(role(check.verdict), check.verdict.label()),
                space(2),
                text(Role::Strong, check.title),
                text(Role::Dim, format!("  {}", check.severity.label())),
            ]);
            for (index, finding) in check.findings.iter().enumerate() {
                if index > 0 {
                    self.blank();
                }
                self.hanging(vec![space(INDENT + 6)], Role::Plain, &clean(&finding.summary));
                for detail in &finding.details {
                    self.hanging(vec![space(INDENT + 8)], Role::Dim, &clean(detail));
                }
                let command = clean(&finding.reproduce);
                let start = vec![space(INDENT + 6), text(Role::Dim, "$ ")];
                if self.shape.wrap_commands {
                    self.hanging(start, Role::Plain, &command);
                } else {
                    self.lines.push([start, vec![text(Role::Plain, command)]].concat());
                }
            }
        }
    }

    fn notes(&mut self, report: &Report) {
        if report.notes.is_empty() {
            return;
        }
        self.blank();
        self.heading("Notes");
        for note in &report.notes {
            self.hanging(vec![space(INDENT)], Role::Dim, &clean(note));
        }
    }

    fn result(&mut self, report: &Report) {
        self.blank();
        self.heading("Result");
        let Some(rating) = report.rating else {
            let reason = report.baseline.problem.as_deref().unwrap_or(if report.checks.is_empty() {
                "nothing was tested"
            } else {
                "no check gave a reliable result"
            });
            self.hanging(vec![space(INDENT), text(Role::Bad, "not rated  ")], Role::Plain, &clean(reason));
            return;
        };
        for group in Group::ALL {
            let Some(score) = group_score(&report.checks, group) else { continue };
            let percent = format!("{:.0}%", score * 100.0);
            let room = self.shape.width.saturating_sub(INDENT + 14 + 6);
            self.lines.push(vec![
                space(INDENT),
                text(Role::Plain, format!("{:<14}", group.label())),
                Span::Bar(score, room.min(24)),
                text(
                    if grade(score) == Role::Good { Role::Dim } else { grade(score) },
                    format!("{percent:>6}"),
                ),
            ]);
        }
        self.blank();
        self.lines.push(vec![
            space(INDENT),
            Span::Stars(rating.stars),
            text(Role::Strong, format!("   {:.1} of 5", rating.stars)),
        ]);
        let mut facts =
            format!("{}, {} in {}", counts(report), runs(report.runs), duration(report.duration_ms));
        if rating.capped {
            facts += &format!("; at most 3 stars because a {} check failed", Severity::Critical.label());
        }
        self.hanging(vec![space(INDENT)], Role::Dim, &facts);
    }
}

fn times(count: u32) -> String {
    if count == 1 { "once".to_owned() } else { format!("{count} times") }
}

fn runs(count: u32) -> String {
    if count == 1 { "1 run".to_owned() } else { format!("{count} runs") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::sample;

    fn plain(lines: &[Line]) -> Vec<String> {
        let show = |span: &Span| match span {
            Span::Text(_, content) => content.clone(),
            Span::Stars(_) => "*".repeat(9),
            Span::Bar(_, columns) => "#".repeat(*columns),
        };
        lines.iter().map(|line| line.iter().map(show).collect()).collect()
    }

    #[test]
    fn no_line_is_wider_than_asked() {
        for width_limit in [40, 60, 80, 100] {
            let shape = Shape { width: width_limit, wrap_commands: true };
            for report in [sample::report(), sample::unrated()] {
                for line in plain(&super::report(&report, shape)) {
                    assert!(width(&line) <= width_limit, "{width_limit}: {line}");
                }
            }
            for line in plain(&list(&crate::scenarios::all(), shape)) {
                assert!(width(&line) <= width_limit, "{width_limit}: {line}");
            }
        }
    }

    #[test]
    fn reproduce_commands_stay_in_one_piece_for_copying() {
        let lines = plain(&super::report(&sample::report(), Shape { width: 40, wrap_commands: false }));
        let command = "$ crashdummy --only kill-torn -- tool \"a & b\"";
        assert!(lines.iter().any(|line| line.trim() == command), "{lines:#?}");
    }

    #[test]
    fn the_result_names_verdicts_and_the_cap() {
        let all =
            plain(&super::report(&sample::report(), Shape { width: 100, wrap_commands: true })).join("\n");
        for expected in
            ["FAIL", "warn", "pass", "skip", "3 passed, 1 warning, 1 failed, 1 skipped", "61 runs"]
        {
            assert!(all.contains(expected), "{expected} is missing in\n{all}");
        }
        assert!(!all.contains('\u{1b}'));
    }

    #[test]
    fn a_command_without_a_rating_shows_the_reason() {
        let all =
            plain(&super::report(&sample::unrated(), Shape { width: 100, wrap_commands: true })).join("\n");
        assert!(all.contains("not rated  a normal run exited with code 7"), "{all}");
        assert!(!all.contains("of 5"), "{all}");
    }
}
