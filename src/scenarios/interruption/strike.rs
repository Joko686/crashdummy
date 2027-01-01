//! Kills the command at many moments, each time in a fresh sandbox.
//!
//! Evenly spaced moments come first: they are repeatable. They miss writes that are
//! short compared with the whole run, so further kills react to the files instead: the
//! sandbox is polled while the command runs, and the kill follows the first change.

use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::context::{Context, human};
use crate::error::Result;
use crate::options::KillAt;
use crate::runner::{Exit, Finished};
use crate::sandbox::Sandbox;
use crate::tree::{Entry, Tree};

/// Polling every file of a large output would be slower than the writes to catch.
const WATCHED: usize = 48;

/// The time that repeated reactions may take with the usual number of kills.
const PATIENCE: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moment {
    /// This long after the start.
    At(Duration),
    /// When anything appears, disappears or changes, e.g. a lock file.
    Stir,
    /// When this many of the files that a normal run writes have changed.
    Outputs(usize),
}

/// One kill that hit the running command.
pub struct Strike {
    pub sandbox: Sandbox,
    /// The killed run.
    pub run: Finished,
    elapsed: Duration,
    /// The kill was a reaction to a change of files.
    reaction: bool,
}

#[derive(Debug, Default)]
pub struct Tally {
    pub landed: usize,
    /// Kills that came after the first visible change in the directory.
    pub after_change: usize,
}

/// Kills the command at every planned moment and lets `look` inspect the result, until
/// `look` breaks. Runs that ended before their kill are not shown to `look`.
pub fn each(ctx: &Context, mut look: impl FnMut(&Strike) -> Result<ControlFlow<()>>) -> Result<Tally> {
    let mut tally = Tally::default();
    for moment in plan(ctx) {
        let sandbox = ctx.sandbox()?;
        let mut spec = ctx.spec(&sandbox)?;
        let mut watch = Watch::new(ctx, &sandbox);
        let run = match moment {
            Moment::At(at) => {
                spec.kill_after = Some(at);
                ctx.run(&spec)?
            }
            Moment::Stir => ctx.spawn(&spec)?.wait_or_kill_when(|_| watch.stirred())?,
            Moment::Outputs(count) => ctx.spawn(&spec)?.wait_or_kill_when(|_| watch.outputs() >= count)?,
        };
        let mut flow = ControlFlow::Continue(());
        if run.exit == Exit::Killed {
            tally.landed += 1;
            tally.after_change += usize::from(watch.stirred());
            let reaction = !matches!(moment, Moment::At(_));
            let strike = Strike { sandbox: sandbox.clone(), elapsed: run.duration, run, reaction };
            flow = look(&strike)?;
        }
        ctx.discard(&sandbox);
        if flow.is_break() {
            break;
        }
    }
    Ok(tally)
}

/// Why nothing can be said if no kill hit.
pub fn never_landed(ctx: &Context) -> String {
    let takes = human(ctx.baseline.duration);
    match ctx.options().kill_at.iter().min() {
        Some(first) => {
            let first = human(Duration::from_millis(first.millis));
            format!("the command ended before {first}, it takes {takes}")
        }
        None => format!("the command ended before it could be killed, it takes {takes}"),
    }
}

impl Tally {
    /// `killed 11 times`
    pub fn text(&self) -> String {
        format!("killed {}", times(self.landed))
    }

    /// `(3 times after the first change)`, so that a reader can tell how much was at stake.
    pub fn stake(&self) -> String {
        match self.after_change {
            0 => "(never after the first change)".to_owned(),
            n if n == self.landed => "(always after the first change)".to_owned(),
            n => format!("({} after the first change)", times(n)),
        }
    }

    /// `11 kills`
    pub fn kills(&self) -> String {
        match self.landed {
            1 => "1 kill".to_owned(),
            n => format!("{n} kills"),
        }
    }
}

fn times(count: usize) -> String {
    match count {
        1 => "once".to_owned(),
        n => format!("{n} times"),
    }
}

impl Strike {
    /// `killed after 43 ms`
    pub fn when(&self) -> String {
        format!("killed after {}", human(self.elapsed))
    }

    pub fn millis(&self) -> u64 {
        self.elapsed.as_millis() as u64
    }

    pub fn at(&self) -> KillAt {
        KillAt { phase: None, millis: self.millis() }
    }

    /// A line for the details if the kill was not planned for this moment.
    pub fn caution(&self) -> Option<String> {
        self.reaction.then(|| {
            "killed right after a file changed; that depends on timing, a rerun may need more than one try"
                .to_owned()
        })
    }
}

fn plan(ctx: &Context) -> Vec<Moment> {
    let options = ctx.options();
    let mut moments = if options.kill_at.is_empty() {
        spread(ctx.baseline.duration, options.kills)
    } else {
        options.kill_at.iter().map(|kill| Moment::At(Duration::from_millis(kill.millis))).collect()
    };
    // Also with `--kill-at`: it is mostly used to reproduce a finding, and the same moment
    // hits something else as soon as the machine is a little slower or faster.
    moments.extend(reactions(watched(ctx).len(), tries(ctx.baseline.duration, options.kills)));
    moments
}

/// The middle of each of `count` equal parts of the run.
fn spread(duration: Duration, count: u32) -> Vec<Moment> {
    let moment = |index: u32| duration.mul_f64((f64::from(index) + 0.5) / f64::from(count));
    // Whole milliseconds can be repeated with `--kill-at`; in a very short run they
    // would all be the same.
    let coarse = duration >= Duration::from_millis(2) * count;
    (0..count).map(moment).map(|at| Moment::At(if coarse { whole_millis(at) } else { at })).collect()
}

/// Reacting to a write is a race that a single try mostly loses: measured on Windows, a
/// kill hit the empty `Cargo.lock` of cargo in one of three tries, and less often on a busy
/// machine. Many tries make two tests of the same command agree. Slow commands get fewer.
fn tries(duration: Duration, kills: u32) -> usize {
    let wanted = kills.saturating_mul(3);
    let patience = PATIENCE.mul_f64(f64::from(kills) / 8.0);
    let affordable = patience.as_secs_f64() / duration.as_secs_f64().max(0.001);
    wanted.min(affordable as u32).max(3) as usize
}

/// The first sign of life, then the first, middle and last output in turn.
fn reactions(outputs: usize, tries: usize) -> Vec<Moment> {
    let mut targets = vec![1, outputs.div_ceil(2), outputs];
    targets.dedup();
    let outputs = targets.into_iter().filter(|_| outputs > 0).map(Moment::Outputs);
    std::iter::once(Moment::Stir).chain(outputs.collect::<Vec<_>>().into_iter().cycle().take(tries)).collect()
}

fn whole_millis(duration: Duration) -> Duration {
    Duration::from_millis(duration.as_millis() as u64)
}

/// The files to poll: what a normal run creates, changes or deletes, or an even
/// selection of it.
fn watched<'a>(ctx: &'a Context) -> Vec<&'a str> {
    let baseline = ctx.baseline;
    let is_dir = |tree: &Tree, path: &str| matches!(tree.entries.get(path), Some(Entry::Dir));
    let files: Vec<&str> = baseline
        .writes
        .iter()
        .map(String::as_str)
        .filter(|path| !is_dir(&baseline.after, path) && !is_dir(&baseline.before, path))
        .collect();
    let step = files.len().div_ceil(WATCHED).max(1);
    files.into_iter().step_by(step).collect()
}

/// Cheap to compare and different after nearly every write.
type Stamp = Option<(u64, Option<SystemTime>)>;

fn stamp(path: &Path) -> Stamp {
    fs::symlink_metadata(path).ok().map(|data| (data.len(), data.modified().ok()))
}

struct Watch {
    /// Existing directories that get outputs. Their time changes with every new name in
    /// them, including lock files and temporary files that are gone at the end.
    dirs: Vec<(PathBuf, Stamp)>,
    /// Outputs that have not changed yet.
    pending: Vec<(PathBuf, Stamp)>,
    changed: usize,
}

impl Watch {
    fn new(ctx: &Context, sandbox: &Sandbox) -> Self {
        let with_stamp = |path: PathBuf| {
            let stamp = stamp(&path);
            (path, stamp)
        };
        let outputs = watched(ctx);
        let mut dirs = vec![sandbox.work.clone()];
        for parent in outputs.iter().filter_map(|path| sandbox.work.join(path).parent().map(Path::to_owned)) {
            if !dirs.contains(&parent) && parent.is_dir() {
                dirs.push(parent);
            }
        }
        Watch {
            dirs: dirs.into_iter().map(with_stamp).collect(),
            pending: outputs.iter().map(|path| with_stamp(sandbox.work.join(path))).collect(),
            changed: 0,
        }
    }

    /// How many outputs have changed since the start.
    fn outputs(&mut self) -> usize {
        let before = self.pending.len();
        self.pending.retain(|(path, known)| stamp(path) == *known);
        self.changed += before - self.pending.len();
        self.changed
    }

    /// Did anything change at all?
    fn stirred(&mut self) -> bool {
        self.dirs.iter().any(|(path, known)| stamp(path) != *known) || self.outputs() > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn millis(list: &[u64]) -> Vec<Moment> {
        list.iter().map(|&ms| Moment::At(Duration::from_millis(ms))).collect()
    }

    #[test]
    fn moments_are_spread_over_the_run() {
        assert_eq!(spread(Duration::from_millis(80), 4), millis(&[10, 30, 50, 70]));
        assert_eq!(spread(Duration::from_millis(99), 1), millis(&[49]));
        let short = spread(Duration::from_millis(4), 8);
        assert_eq!(short[0], Moment::At(Duration::from_micros(250)));
        assert_eq!(short.len(), 8);
    }

    #[test]
    fn reactions_cover_first_middle_and_last_output() {
        assert_eq!(reactions(0, 5), [Moment::Stir]);
        assert_eq!(reactions(1, 2)[1..], [1, 1].map(Moment::Outputs));
        assert_eq!(reactions(2, 3)[1..], [1, 2, 1].map(Moment::Outputs));
        assert_eq!(reactions(9, 4)[1..], [1, 5, 9, 1].map(Moment::Outputs));
    }

    #[test]
    fn slow_commands_are_not_repeated_as_often() {
        assert_eq!(tries(Duration::from_millis(80), 8), 24);
        assert_eq!(tries(Duration::from_secs(1), 8), 6);
        assert_eq!(tries(Duration::from_secs(60), 8), 3);
        assert_eq!(tries(Duration::from_millis(80), 40), 120);
        assert_eq!(tries(Duration::ZERO, 1), 3);
    }
}
