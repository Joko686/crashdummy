//! Programs that keep running: desktop apps and servers.
//!
//! They store settings outside the working directory and are killed here on purpose, so
//! they run with a home directory of their own ([`place`]), and the system keeps them from
//! writing anywhere else ([`guard`]). [`run`] does for them what
//! [`engine::run`](crate::engine::run) does for commands, and the report is the same.

pub mod bench;
pub mod checks;
mod data;
pub mod facts;
pub mod guard;
pub mod options;
pub mod place;
pub mod process;
pub mod ready;
pub mod session;
pub mod strike;
pub mod watch;

use std::cell::OnceCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bench::{Bench, With};
use checks::Check;
use facts::{Expected, Facts};
use options::AppOptions;
use place::Image;
use session::{End, Start, Stop};
use strike::Strikes;

use crate::context::source_dir;
use crate::engine::{self, Observer};
use crate::error::Result;
use crate::model::{BaselineReport, Report};
use crate::options::{Options, Phase};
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
    /// What its files say after every run.
    pub expected: Expected,
    /// How long the `--use` command takes.
    pub use_time: Duration,
    /// Files that usually change until it is ready, in use, and while it stops.
    pub changes: [Vec<PathBuf>; 3],
    strikes: OnceCell<Strikes>,
}

const RUNS: u32 = 3;

impl Normal {
    /// How long a start may take, derived from the normal one.
    pub fn patience(&self, options: &Options) -> Duration {
        (self.ready * 10).max(Duration::from_secs(10)).min(options.timeout)
    }

    /// Does it write anything at all, as far as the last normal run shows?
    pub fn writes(&self) -> bool {
        self.changes.iter().any(|files| !files.is_empty())
    }

    pub fn stop_time(&self) -> Duration {
        self.stops.last().map(|stop| stop.took).unwrap_or_default()
    }

    pub fn stops_cleanly(&self) -> bool {
        self.stops.iter().all(|stop| stop.end == End::Clean)
    }

    pub fn changed_in(&self, phase: Phase) -> &[PathBuf] {
        match phase {
            Phase::First | Phase::Start => &self.changes[0],
            Phase::Idle => &[],
            Phase::Use => &self.changes[1],
            Phase::Stop => &self.changes[2],
        }
    }

    /// The kills that several checks look at.
    pub fn strikes(&self, bench: &Bench) -> Result<&Strikes> {
        if self.strikes.get().is_none() {
            let _ = self.strikes.set(strike::all(bench, self)?);
        }
        Ok(self.strikes.get_or_init(Strikes::default))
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
    notes.extend(bench.notes.iter().cloned());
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
        let control = bench.cycle(&bench.place, normal.patience(options), With::EVERYTHING)?;
        if let Some(drift) = control.problem(app) {
            rating = None;
            notes.push(paths.shorten(&format!(
                "not scored: a normal run at the end went wrong, other than the first ones (the app {drift}); \
                 it depends on something outside its directories, so the results above are unreliable"
            )));
        }
    }
    bench.check_originals()?;
    if options.keep {
        notes.push(format!("kept all files in {}", space.root().display()));
    }
    let report = engine::report(options, baseline, rating, done, notes, bench.runs(), started);
    engine::finish(report, options, &space, &paths, observer)
}

/// Runs the app normally: once as a new one, then with the files of that first run.
fn measure(bench: &Bench, report: &mut BaselineReport, notes: &mut Vec<String>) -> Result<Option<Normal>> {
    let place = &bench.place;
    let read = || Facts::read(place, &bench.options.ignore);
    let mut used = None;
    let (mut times, mut stops, mut facts) = (Vec::new(), Vec::new(), Vec::new());
    let (mut use_time, mut changes) = Default::default();
    for number in 1..=RUNS {
        place.reset(used.as_ref().unwrap_or(&bench.unused))?;
        let cycle = bench.cycle(place, bench.options.timeout, With::EVERYTHING)?;
        report.runs = number;
        if number == 1 {
            // Better now than after everything else.
            bench.check_originals()?;
        }
        if let Some(problem) = cycle.problem(bench.app) {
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
        facts.push(read());
        (use_time, changes) = (cycle.use_time, cycle.changes);
        if used.is_none() {
            used = Some(bench.save()?);
        }
    }
    // What an app that nobody has used contains, to know what the user has added to it.
    let mut new = None;
    if bench.app.exercise.is_some() || !bench.app.data.is_empty() {
        place.reset(&bench.blank)?;
        if bench.cycle(place, bench.options.timeout, With::NOTHING)?.problem(bench.app).is_none() {
            new = Some(read());
        }
    }
    times.sort();
    let ready = times[times.len() / 2];
    report.duration_ms = ready.as_millis() as u64;
    Ok(used.map(|used| Normal {
        ready,
        used,
        stops,
        expected: Expected::new(&facts, new.as_ref()),
        use_time,
        changes,
        strikes: OnceCell::new(),
    }))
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
    } else if cfg!(windows) {
        "the app cannot write outside its test directory or to the registry, nor open named pipes of its \
         own; one that insists on that does not start here"
            .to_owned()
    } else {
        "the app cannot write outside its test directory; one that insists on that does not start here"
            .to_owned()
    })
}
