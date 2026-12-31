//! Runs baseline, scenarios and the closing control run, and builds the report.

use std::path::Path;
use std::time::Instant;

use crate::baseline;
use crate::context::{Context, Lab, source_dir};
use crate::error::{Error, Result};
use crate::model::{BaselineReport, CheckReport, Report, SCHEMA};
use crate::options::Options;
use crate::rating;
use crate::resolve::resolve_program;
use crate::sandbox::{Workspace, canonical};
use crate::scenario::{Info, Outcome, Scenario};
use crate::shorten::Paths;

/// Gets told about progress while the test runs. All methods default to nothing.
pub trait Observer {
    /// The directory was copied and the first baseline run is about to start.
    fn started(&self, _command: &[String], _workspace: &Path) {}
    fn baseline_done(&self, _baseline: &BaselineReport) {}
    /// Check `number` of `total` begins.
    fn check_started(&self, _info: &Info, _number: usize, _total: usize) {}
    fn check_done(&self, _check: &CheckReport) {}
}

pub struct Silent;
impl Observer for Silent {}

/// The scenarios selected by `--only` and `--skip`, in report order.
pub fn select<'s>(all: &'s [&'s dyn Scenario], options: &Options) -> Result<Vec<&'s dyn Scenario>> {
    for wanted in options.only.iter().chain(&options.skip) {
        if !all.iter().any(|s| s.info().id == wanted) {
            return Err(Error::msg(format!("unknown check '{wanted}'; see crashdummy --list")));
        }
    }
    let mut chosen: Vec<&dyn Scenario> = all
        .iter()
        .copied()
        .filter(|s| {
            let id = s.info().id;
            (options.only.is_empty() || options.only.iter().any(|o| o == id))
                && !options.skip.iter().any(|o| o == id)
        })
        .collect();
    if chosen.is_empty() {
        return Err(Error::msg("no checks left to run"));
    }
    chosen.sort_by_key(|s| s.info().group);
    Ok(chosen)
}

pub fn run(options: &Options, scenarios: &[&dyn Scenario], observer: &dyn Observer) -> Result<Report> {
    let started = Instant::now();
    let scenarios = select(scenarios, options)?;
    let source = canonical(&source_dir(options))?;
    // Checked before copying, so that a typo is answered at once.
    let name = options.command[0].to_string_lossy();
    if resolve_program(&name, &source).is_none() {
        return Err(Error::msg(format!("command not found: {name}")));
    }
    refuse_outside_arguments(options, &source)?;
    let space = Workspace::create(&source, &options.exclude, options.limits, options.keep)?;
    let lab = Lab::new(options, &space);
    observer.started(&options.command_text(), space.root());

    let mut notes = space.notes.clone();
    let measured = baseline::measure(&lab)?;
    observer.baseline_done(&measured.report);
    let paths = Paths::new(space.root());
    notes.extend(measured.notes.iter().map(|note| paths.shorten(note)));

    let mut checks = Vec::new();
    let mut rating = None;
    if let Some(baseline) = &measured.baseline {
        let ctx = Context::new(&lab, baseline);
        for (index, scenario) in scenarios.iter().enumerate() {
            observer.check_started(&scenario.info(), index + 1, scenarios.len());
            let check = check(*scenario, &ctx, &lab)?;
            observer.check_done(&check);
            checks.push(check);
        }
        rating = rating::rate(&checks);
        if let Some(drift) = control_run(&ctx)? {
            rating = None;
            notes.push(format!(
                "not scored: a normal run at the end no longer matched the first ones ({drift}); \
                 the command depends on something outside its directory, so the results above are unreliable"
            ));
        }
    }
    if options.keep {
        notes.push(format!("kept all sandboxes in {}", space.root().display()));
    }

    Ok(Report {
        schema: SCHEMA,
        version: env!("CARGO_PKG_VERSION"),
        command: options.command_text(),
        platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        baseline: measured.report,
        rating,
        checks,
        notes,
        runs: lab.runs(),
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

fn check(scenario: &dyn Scenario, ctx: &Context, lab: &Lab) -> Result<CheckReport> {
    let info = scenario.info();
    let started = Instant::now();
    let runs = lab.runs();
    let mut outcome = match scenario.run(ctx) {
        Ok(outcome) => outcome,
        Err(Error::Interrupted) => return Err(Error::Interrupted),
        Err(error) => Outcome::skip(format!("could not be tested: {error}")),
    };
    let paths = Paths::new(lab.space.root());
    outcome.summary = paths.shorten(&outcome.summary);
    for finding in &mut outcome.findings {
        finding.summary = paths.shorten(&finding.summary);
        for detail in &mut finding.details {
            *detail = paths.shorten(detail);
        }
    }
    Ok(CheckReport {
        id: info.id,
        title: info.title,
        group: info.group,
        severity: info.severity,
        verdict: outcome.verdict,
        summary: outcome.summary,
        findings: outcome.findings,
        runs: lab.runs() - runs,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

/// One more undisturbed run. If it differs from the baseline, something outside the
/// sandbox changed in the meantime and the comparisons cannot be trusted.
fn control_run(ctx: &Context) -> Result<Option<String>> {
    let sandbox = ctx.sandbox()?;
    let run = ctx.run(&ctx.spec(&sandbox)?)?;
    let problem = ctx.judge(&sandbox, &run)?.problem();
    ctx.discard(&sandbox);
    Ok(problem)
}

/// Arguments that name the original directory bypass the sandbox: the command would be
/// killed while it writes to the user's real files.
fn refuse_outside_arguments(options: &Options, source: &Path) -> Result<()> {
    let plain = |text: &str| {
        let text = text.replace('\\', "/");
        if cfg!(windows) { text.to_lowercase() } else { text }
    };
    let source = plain(&source.to_string_lossy());
    if options.allow_outside || source.trim_end_matches('/').len() < 3 {
        return Ok(());
    }
    match options.command_text().iter().skip(1).find(|arg| plain(arg).contains(&source)) {
        None => Ok(()),
        Some(arg) => Err(Error::msg(format!(
            "the argument '{arg}' points to the original directory, so runs would work on your real files\n\
             use a path relative to the tested directory, or pass --allow-outside if that is fine"
        ))),
    }
}
