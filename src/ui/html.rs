//! The report as one self-contained page: no scripts, no requests, light and dark.

use std::fmt::Write as _;

use super::marker::{marker, stars};
use super::text::{clean, escape};
use super::{baseline, counts, duration};
use crate::model::{CheckReport, Group, Report, Verdict};
use crate::quote;
use crate::rating::group_score;

const STYLE: &str = include_str!("report.css");

pub fn render(report: &Report) -> String {
    let command = safe(&quote::line(&report.command));
    let title = match report.rating {
        Some(rating) => format!("{:.1} of 5 stars: {command}", rating.stars),
        None => format!("Not rated: {command}"),
    };
    let mut out = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title}</title>\n<style>\n{STYLE}</style>\n</head>\n<body>\n\
         <div class=\"brand\"><svg width=\"20\" height=\"20\" viewBox=\"0 0 20 20\" aria-hidden=\"true\">{}</svg>\
         <strong>crashdummy</strong> {}</div>\n<main>\n<h1>{command}</h1>\n",
        marker(10.0, 10.0, 8.5),
        escape(report.version),
    );
    result(&mut out, report);
    findings(&mut out, report);
    checks(&mut out, report);
    if !report.notes.is_empty() {
        out.push_str("<h2>Notes</h2>\n");
        for note in &report.notes {
            let _ = writeln!(out, "<p>{}</p>", safe(note));
        }
    }
    let _ = write!(
        out,
        "<h2>How the rating works</h2>\n\
         <p>Each check counts by its severity: critical 3, major 2, minor 1. A pass earns all of it, a warning \
         half, a failure nothing. Skipped checks are left out. The share is turned into five stars and rounded \
         down to half a star. A failed critical check, one that can lose or damage data, limits the rating to \
         three stars.</p>\n</main>\n\
         <footer>{} runs in {} on {}. Every run used a temporary copy of the directory.</footer>\n\
         </body>\n</html>\n",
        report.runs,
        duration(report.duration_ms),
        escape(&report.platform),
    );
    out
}

fn safe(text: &str) -> String {
    escape(&clean(text))
}

fn class(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Pass => "pass",
        Verdict::Warn => "warn",
        Verdict::Fail => "fail",
        Verdict::Skip => "skip",
    }
}

fn result(out: &mut String, report: &Report) {
    let Some(rating) = report.rating else {
        let reason = report.baseline.problem.as_deref().unwrap_or("no check gave a reliable result");
        let _ = writeln!(
            out,
            "<section class=\"result\"><p class=\"number\">Not rated</p><p>{}</p></section>",
            safe(reason)
        );
        return;
    };
    let _ = write!(
        out,
        "<p class=\"soft\">A normal run: {}</p>\n<section class=\"result\">\n<div>\
         <svg viewBox=\"0 0 150 30\" role=\"img\" aria-label=\"{:.1} of 5 stars\">{}</svg>\
         <p class=\"number\">{:.1} <span>of 5 stars</span></p><p class=\"soft\">{}",
        baseline(report),
        rating.stars,
        stars(1.0, 1.0, 28.0, 30.0, rating.stars, "var(--star)", "var(--empty)"),
        rating.stars,
        counts(report),
    );
    if rating.capped {
        out.push_str(". At most three stars, because a critical check failed.");
    }
    out.push_str("</p></div>\n<dl class=\"groups\">\n");
    for group in Group::ALL {
        let Some(score) = group_score(&report.checks, group) else { continue };
        let percent = format!("{:.0}%", score * 100.0);
        let color = match super::layout::grade(score) {
            super::layout::Role::Good => "pass",
            super::layout::Role::Warn => "warn",
            _ => "fail",
        };
        let _ = writeln!(
            out,
            "<dt>{}</dt><dd class=\"bar {color}\"><i style=\"width:{percent}\"></i></dd>\
             <dd class=\"percent {}\">{percent}</dd>",
            group.label(),
            if color == "pass" { "soft" } else { color }
        );
    }
    out.push_str("</dl>\n</section>\n");
}

fn findings(out: &mut String, report: &Report) {
    let mut with_findings = report.checks.iter().filter(|c| !c.findings.is_empty()).peekable();
    if with_findings.peek().is_none() {
        return;
    }
    out.push_str("<h2>Findings</h2>\n");
    for check in with_findings {
        let _ = writeln!(
            out,
            "<section class=\"finding\"><h3><span class=\"verdict {}\">{}</span> {} \
             <span class=\"soft\">({})</span></h3>",
            class(check.verdict),
            check.verdict.label(),
            check.title,
            check.severity.label()
        );
        for finding in &check.findings {
            let _ = writeln!(out, "<p>{}</p>", safe(&finding.summary));
            if !finding.details.is_empty() {
                out.push_str("<ul>");
                for detail in &finding.details {
                    let _ = write!(out, "<li>{}</li>", safe(detail));
                }
                out.push_str("</ul>\n");
            }
            let _ = writeln!(out, "<pre tabindex=\"0\">{}</pre>", safe(&finding.reproduce));
        }
        out.push_str("</section>\n");
    }
}

fn checks(out: &mut String, report: &Report) {
    if report.checks.is_empty() {
        return;
    }
    out.push_str("<h2>All checks</h2>\n<table>\n");
    for group in Group::ALL {
        let members: Vec<&CheckReport> = report.checks.iter().filter(|c| c.group == group).collect();
        if members.is_empty() {
            continue;
        }
        let _ = writeln!(out, "<tbody><tr><th colspan=\"3\" scope=\"rowgroup\">{}</th></tr>", group.label());
        for check in members {
            let _ = writeln!(
                out,
                "<tr class=\"check\"><td class=\"mark\"><span class=\"verdict {}\">{}</span></td>\
                 <td class=\"name\">{}</td><td class=\"soft\">{}</td></tr>",
                class(check.verdict),
                check.verdict.label(),
                check.title,
                safe(&check.summary)
            );
        }
        out.push_str("</tbody>\n");
    }
    out.push_str("</table>\n");
}

#[cfg(test)]
mod tests {
    use crate::ui::sample;

    #[test]
    fn hostile_text_stays_text_and_nothing_is_loaded() {
        let page = super::render(&sample::report());
        assert!(!page.contains("<script"));
        assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!page.contains("http"), "the page must not refer to anything outside");
        assert!(!page.contains('\u{1b}'));
        assert!(super::render(&sample::unrated()).contains("Not rated"));
    }
}
