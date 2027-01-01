//! Runs baseline, scenarios and the closing control run, and builds the report.

use std::time::Instant;

use crate::baseline;
use crate::bundle;
use crate::context::{Context, Lab, source_dir};
use crate::error::{Error, Result};
use crate::model::{BaselineReport, CheckReport, Report, SCHEMA};
use crate::options::Options;
use crate::outside;
use crate::rating;
use crate::sandbox::{Workspace, canonical};
use crate::scenario::{Info, Outcome, Scenario};
use crate::shorten::Paths;

/// Gets told about progress while the test runs. All methods default to nothing.
pub trait Observer {
    /// The directory was copied and the first baseline run is about to start. `total` is
    /// the number of checks.
    fn started(&self, _command: &[String], _total: usize) {}
    fn baseline_done(&self, _baseline: &BaselineReport) {}
    /// Check `number` of `total` begins.
    fn check_started(&self, _info: &Info, _number: usize, _total: usize) {}
    fn check_done(&self, _check: &CheckReport) {}
    /// All checks are done and the closing normal run begins.
    fn control_started(&self) {}
    fn finished(&self, _report: &Report) {}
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
    outside::check_command(options, &source)?;
    let space = Workspace::create(&source, options)?;
    let lab = Lab::new(options, &space);
    observer.started(&options.command_text(), scenarios.len());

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
        observer.control_started();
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

    let mut report = Report {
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
    };
    // Here, because the copies that a bundle is made of are removed with `space`.
    if let Some(dir) = &options.bundle
        && let Err(error) = bundle::write(dir, &report, options, &space)
    {
        if matches!(error, Error::Interrupted) {
            return Err(error);
        }
        report.notes.push(format!("the bundle was not written: {}", paths.shorten(&error.to_string())));
    }
    observer.finished(&report);
    Ok(report)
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
