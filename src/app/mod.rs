//! Programs that keep running: desktop apps and servers.
//!
//! They store settings outside the working directory and are killed here on purpose, so
//! they run with a home directory of their own ([`place`]), and the system keeps them from
//! writing anywhere else ([`guard`]). [`run`] does for them what
//! [`engine::run`](crate::engine::run) does for commands, and the report is the same.

pub mod bench;
pub mod checks;
pub mod guard;
pub mod options;
pub mod place;
pub mod process;
pub mod ready;
pub mod session;

use std::time::{Duration, Instant};

use bench::{Bench, Cycle};
use checks::Check;
use options::AppOptions;
use place::Image;
use session::{Start, Stop};

use crate::context::source_dir;
use crate::engine::{self, Observer};
use crate::error::Result;
use crate::model::{BaselineReport, Report};
use crate::options::Options;
use crate::outside;
use crate::sandbox::{Workspace, canonical};
use crate::shorten::Paths;

/// How the app behaves when nothing disturbs it.
#[derive(Debug)]
pub struct Normal {
    /// Median time until it is ready.
    pub ready: Duration,
    /// The files after its first run. A used app has more to lose than a new one.
    pub used: Image,
    pub stops: Vec<Stop>,
}

const RUNS: u32 = 3;

impl Normal {
    /// How long a start may take, derived from the normal one.
    pub fn patience(&self, options: &Options) -> Duration {
        (self.ready * 10).max(Duration::from_secs(10)).min(options.timeout)
    }
}

pub fn run(
    options: &Options,
    app: &AppOptions,
    checks: &[&dyn Check],
    observer: &dyn Observer,
) -> Result<Report> {
    let started = Instant::now();
    let checks = engine::select(checks, |check| check.info(), options)?;
    let source = canonical(&source_dir(options))?;
    outside::check_command(options, &source)?;
    let space = Workspace::create(&source, options)?;
    let bench = Bench::new(options, app, &space)?;
    observer.started(&options.command_text(), checks.len());

    let paths = Paths::new(space.root());
    let mut notes = space.notes.clone();
    let mut baseline = BaselineReport::default();
    let normal = measure(&bench, &mut baseline, &mut notes)?;
    let shorten = |notes: &mut Vec<String>| notes.iter_mut().for_each(|note| *note = paths.shorten(note));
    shorten(&mut notes);
    observer.baseline_done(&baseline);

    let mut done = Vec::new();
    let mut rating = None;
    if let Some(normal) = &normal {
        for (index, check) in checks.iter().enumerate() {
            let info = check.info();
            observer.check_started(&info, index + 1, checks.len());
            let report = engine::check(&info, &paths, || bench.runs(), || check.run(&bench, normal))?;
            observer.check_done(&report);
            done.push(report);
        }
        rating = crate::rating::rate(&done);
        observer.control_started();
        bench.place.reset(&normal.used)?;
        let control = bench.cycle(normal.patience(options))?;
        if let Some(drift) = problem(&control, app) {
            rating = None;
            notes.push(paths.shorten(&format!(
                "not scored: a normal run at the end went wrong, other than the first ones (the app {drift}); \
                 it depends on something outside its directories, so the results above are unreliable"
            )));
        }
    }
    if options.keep {
        notes.push(format!("kept all files in {}", space.root().display()));
    }
    let report = engine::report(options, baseline, rating, done, notes, bench.runs(), started);
    engine::finish(report, options, &space, &paths, observer)
}

/// Runs the app normally: once as a new one, then with the files of that first run.
fn measure(bench: &Bench, report: &mut BaselineReport, notes: &mut Vec<String>) -> Result<Option<Normal>> {
    let mut used = None;
    let (mut times, mut stops) = (Vec::new(), Vec::new());
    for number in 1..=RUNS {
        bench.place.reset(used.as_ref().unwrap_or(&bench.unused))?;
        let cycle = bench.cycle(bench.options.timeout)?;
        report.runs = number;
        if let Some(problem) = problem(&cycle, bench.app) {
            let which = if number == 1 { String::new() } else { format!(" (start {number} of {RUNS})") };
            report.problem = Some(format!("the app {problem}{which}"));
            notes.extend(cycle.stderr);
            notes.extend(hint(bench, &cycle.start));
            return Ok(None);
        }
        if let Start::Ready(time, sign) = cycle.start {
            times.push(time);
            report.ready = Some(sign);
        }
        stops.extend(cycle.stop);
        if used.is_none() {
            used = Some(bench.save()?);
        }
    }
    times.sort();
    let ready = times[times.len() / 2];
    report.duration_ms = ready.as_millis() as u64;
    Ok(used.map(|used| Normal { ready, used, stops }))
}

/// What is wrong with an undisturbed run, to go after "the app". How it stopped is the
/// business of a check.
fn problem(cycle: &Cycle, app: &AppOptions) -> Option<String> {
    cycle.start.problem(&app.ready).or_else(|| cycle.problem.clone())
}

/// What may be the reason if an app does not even start here.
fn hint(bench: &Bench, start: &Start) -> Option<String> {
    if matches!(start, Start::Ready(..)) {
        return None;
    }
    let path =
        crate::resolve::resolve_program(&bench.options.command[0].to_string_lossy(), &bench.place.work)?;
    let electron = path.parent().is_some_and(|dir| dir.join("resources").join("app.asar").exists());
    Some(if cfg!(windows) && electron {
        "this is an Electron app, and those do not start while the system protects your files from them"
            .to_owned()
    } else {
        "the app cannot write outside its test directory; one that insists on that does not start here"
            .to_owned()
    })
}
