//! Kills an app at many moments of its life and starts it again each time.
//!
//! Like for commands, evenly spaced moments come first, and further kills follow as soon as
//! a file changes. What came out is used by two checks, so the work is done once.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::Normal;
use super::bench::{Bench, With};
use super::facts::{Damage, Facts};
use super::session::{End, Session, Start};
use super::watch::Watch;
use crate::context::human;
use crate::error::{Error, Result};
use crate::evidence::{Run, Saved, Seen, copy_to};
use crate::options::{KillAt, Phase};
use crate::runner::Exit;
use crate::{interrupt, runner};

/// The time that repeated reactions may take with the usual number of kills.
const PATIENCE: Duration = Duration::from_secs(24);

/// After this many bad restarts the verdict is clear, and each costs a lot of time.
const ENOUGH: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Moment {
    /// This long after the phase began.
    At(Phase, Duration),
    /// When this many of the files that usually change in this phase have changed.
    Change(Phase, usize),
}

/// One kill, and what happened at the next start.
#[derive(Debug)]
pub struct Attempt {
    pub phase: Phase,
    after: Duration,
    /// The kill was a reaction to a change of files.
    reaction: bool,
    /// Why the next start did not work.
    pub restart: Option<String>,
    /// Did the start after that one work? Only known if the next one did not.
    pub recovered: bool,
    pub stderr: Vec<String>,
    /// Was there a normal end after the next start, so that the files can be compared?
    pub judged: bool,
    pub damages: Vec<Damage>,
    /// For `--bundle`.
    runs: Vec<Run>,
    files: Vec<Saved>,
}

#[derive(Debug, Default)]
pub struct Strikes {
    pub attempts: Vec<Attempt>,
    /// The app could not even be brought to the planned moment.
    pub trouble: usize,
}

impl Attempt {
    /// `killed 5 ms after it was asked to stop`
    pub fn when(&self) -> String {
        let after = human(self.after);
        match self.phase {
            Phase::First => format!("killed {after} after its very first start"),
            Phase::Start => format!("killed {after} after its start"),
            Phase::Idle => "killed while it was ready and idle".to_owned(),
            Phase::Use => format!("killed {after} after the begin of its use"),
            Phase::Stop => format!("killed {after} after it was asked to stop"),
        }
    }

    pub fn at(&self) -> KillAt {
        KillAt { phase: Some(self.phase), millis: self.after.as_millis() as u64 }
    }

    /// A line for the details if the kill was not planned for this moment.
    pub fn caution(&self) -> Option<String> {
        self.reaction.then(|| {
            "killed right after a file changed; that depends on timing, a rerun may need more than one try"
                .to_owned()
        })
    }

    pub fn seen(&self, path: Option<&str>) -> Seen {
        let wanted = |saved: &&Saved| path.is_none_or(|path| saved.path == path);
        Seen {
            moment: None,
            runs: self.runs.clone(),
            files: self.files.iter().filter(wanted).cloned().collect(),
        }
    }
}

impl Strikes {
    /// `killed 12 times: 4 while starting, 1 while idle, 7 while stopping`
    pub fn text(&self) -> String {
        let parts: Vec<String> = [
            ("at the very first start", Phase::First),
            ("while starting", Phase::Start),
            ("while idle", Phase::Idle),
            ("in use", Phase::Use),
            ("while stopping", Phase::Stop),
        ]
        .into_iter()
        .map(|(name, phase)| (name, self.attempts.iter().filter(|a| a.phase == phase).count()))
        .filter(|&(_, count)| count > 0)
        .map(|(name, count)| format!("{count} {name}"))
        .collect();
        format!("killed {} ({})", self.kills(), parts.join(", "))
    }

    fn kills(&self) -> String {
        match self.attempts.len() {
            1 => "once".to_owned(),
            n => format!("{n} times"),
        }
    }
}

pub fn all(bench: &Bench, normal: &Normal) -> Result<Strikes> {
    let mut strikes = Strikes::default();
    for moment in plan(bench, normal) {
        match strike(bench, normal, moment)? {
            Hit::Landed(attempt) => strikes.attempts.push(attempt),
            Hit::Missed => {}
            Hit::Trouble => strikes.trouble += 1,
        }
        if strikes.attempts.iter().filter(|attempt| attempt.restart.is_some()).count() >= ENOUGH {
            break;
        }
    }
    Ok(strikes)
}

enum Hit {
    Landed(Attempt),
    /// The app was faster.
    Missed,
    Trouble,
}

fn strike(bench: &Bench, normal: &Normal, moment: Moment) -> Result<Hit> {
    let (Moment::At(phase, _) | Moment::Change(phase, _)) = moment;
    let first = phase == Phase::First;
    let place = &bench.place;
    place.reset(if first { &bench.unused } else { &normal.used })?;
    let patience = normal.patience(bench.options);

    let session = bench.start(place)?;
    let (mut session, after) = match bring_to(bench, normal, session, moment, patience)? {
        Reached::Kill(session, after) => (session, after),
        Reached::Missed => return Ok(Hit::Missed),
        Reached::Trouble => return Ok(Hit::Trouble),
    };
    session.app.kill()?;
    bench.check()?;
    let wanted = bench.options.bundle.is_some();
    let killed = wanted.then(|| Run::new("the killed run", &session.finished(Exit::Killed)));
    let after_kill = if wanted { Some(bench.save()?) } else { None };

    // Nothing was used at the first start, so nothing can be verified.
    let with = if first { With::NOTHING } else { With { exercise: false, verify: true } };
    let next = bench.cycle(place, patience, with)?;
    let restart = next.problem(bench.app);
    let orderly = next.stop.as_ref().is_some_and(|stop| stop.end == End::Clean) || !normal.stops_cleanly();
    let mut damages = Vec::new();
    let judged = restart.is_none() && orderly && !first;
    if judged {
        damages = normal.expected.damages(&Facts::read(place, &bench.options.ignore));
    }
    let mut files = Vec::new();
    if let Some(after_kill) = &after_kill {
        let changed: Vec<PathBuf> = normal.changes.iter().flatten().cloned().collect();
        let affected: Vec<String> = match &damages[..] {
            [] if restart.is_some() => {
                changed.iter().map(|path| super::watch::shown(place, path)).take(20).collect()
            }
            damages => damages.iter().map(|damage| damage.path.clone()).collect(),
        };
        let keep = |file: PathBuf| copy_to(bench.scratch(), &file);
        files = affected
            .into_iter()
            .map(|path| Saved {
                broken: keep(after_kill.find(&path)),
                after_rerun: keep(place.find(&path)),
                intact: keep(normal.used.find(&path)),
                path,
            })
            .collect();
        after_kill.discard();
    }
    let recovered = restart.is_some() && bench.cycle(place, patience, with)?.problem(bench.app).is_none();
    Ok(Hit::Landed(Attempt {
        phase,
        after,
        reaction: matches!(moment, Moment::Change(..)),
        restart,
        recovered,
        judged,
        damages,
        runs: killed.into_iter().chain([Run::new("the next start", &next.output)]).collect(),
        stderr: next.stderr,
        files,
    }))
}

enum Reached {
    /// Time to kill it, this long after the phase began.
    Kill(Box<Session>, Duration),
    Missed,
    Trouble,
}

/// Lets the app run until the moment to kill it.
fn bring_to(
    bench: &Bench,
    normal: &Normal,
    mut session: Session,
    moment: Moment,
    patience: Duration,
) -> Result<Reached> {
    let (Moment::At(phase, _) | Moment::Change(phase, _)) = moment;
    let wait = |session: &mut Session, begun: Instant, longest: Duration, watch: &mut Watch| {
        let mut pause = Duration::ZERO;
        loop {
            if interrupt::requested() {
                return Err(Error::Interrupted);
            }
            let now = match moment {
                Moment::At(_, at) => begun.elapsed() >= at,
                Moment::Change(_, count) => watch.changed() >= count,
            };
            if now {
                return Ok(Some(begun.elapsed()));
            }
            if session.has_ended()? || begun.elapsed() >= longest {
                return Ok(None);
            }
            // Short at first, since most writes come right away.
            std::thread::sleep(pause);
            pause = (pause + Duration::from_micros(50)).min(Duration::from_millis(1));
        }
    };
    let reached = |session: Session, after: Option<Duration>| match after {
        Some(after) => Reached::Kill(Box::new(session), after),
        None => Reached::Missed,
    };
    let mut watch = Watch::new(normal.changed_in(phase));
    if matches!(phase, Phase::First | Phase::Start) {
        let begun = session.started();
        let after = wait(&mut session, begun, patience, &mut watch)?;
        return Ok(reached(session, after));
    }
    if !matches!(session.until_ready(patience)?, Start::Ready(..)) || !session.settle()? {
        return Ok(Reached::Trouble);
    }
    if phase == Phase::Idle {
        return Ok(Reached::Kill(Box::new(session), Duration::ZERO));
    }
    if let Some(line) = &bench.app.exercise {
        if phase == Phase::Use {
            watch = Watch::new(normal.changed_in(phase));
            let begun = Instant::now();
            // Dropping it ends the command, which has nobody to talk to any more.
            let _using = runner::spawn(&bench.shell_spec(line))?;
            let after = wait(&mut session, begun, patience, &mut watch)?;
            return Ok(reached(session, after));
        }
        if bench.shell(&bench.place, "use", line)?.is_some() {
            return Ok(Reached::Trouble);
        }
    }
    watch = Watch::new(normal.changed_in(phase));
    let begun = Instant::now();
    session.app.ask_to_stop()?;
    let after = wait(&mut session, begun, bench.app.stop_timeout, &mut watch)?;
    Ok(reached(session, after))
}

fn plan(bench: &Bench, normal: &Normal) -> Vec<Moment> {
    let kills = bench.options.kills;
    let used = bench.app.exercise.is_some();
    let mut moments = Vec::new();
    if bench.options.kill_at.is_empty() {
        let mut spread = |phase, length: Duration, count: u32| {
            let at = |index| length.mul_f64((f64::from(index) + 0.5) / f64::from(count));
            moments.extend((0..count).map(|index| Moment::At(phase, at(index))));
        };
        spread(Phase::First, normal.ready, kills.div_ceil(8));
        spread(Phase::Start, normal.ready, (kills * 3).div_ceil(8));
        spread(Phase::Idle, Duration::ZERO, 1);
        if used {
            spread(Phase::Use, normal.use_time, kills.div_ceil(4));
        }
        spread(Phase::Stop, normal.stop_time(), kills.div_ceil(4));
    } else {
        let at = |kill: &KillAt| {
            Moment::At(kill.phase.unwrap_or(Phase::Start), Duration::from_millis(kill.millis))
        };
        moments.extend(bench.options.kill_at.iter().map(at));
    }
    // Two starts, and the breaks in which the app is left alone.
    let cost = normal.ready * 2 + normal.stop_time() + Duration::from_secs(1);
    let budget = PATIENCE.mul_f64(f64::from(kills) / 8.0);
    let tries = (budget.as_secs_f64() / cost.as_secs_f64()) as usize;
    moments.extend(reactions(|phase| normal.changed_in(phase).len(), tries.min(kills as usize * 3)));
    moments
}

/// The first, the last and the middle change in every phase that has any, in turn.
fn reactions(changes: impl Fn(Phase) -> usize, tries: usize) -> Vec<Moment> {
    let mut round = Vec::new();
    for pick in [|_| 1, |all: usize| all, |all: usize| all.div_ceil(2)] {
        for phase in [Phase::Stop, Phase::Use, Phase::Start] {
            let all = changes(phase);
            if all > 0 {
                round.push(Moment::Change(phase, pick(all)));
            }
        }
    }
    // A slow app gets at least one for every phase.
    let phases = round.len() / 3;
    round.iter().copied().cycle().take(if round.is_empty() { 0 } else { tries.max(phases) }).collect()
}

/// Is this file, as named in a report, in the work directory or the home directory?
pub fn find(work: &Path, home: &Path, shown: &str) -> PathBuf {
    match shown.strip_prefix("~/") {
        Some(inside) => home.join(inside),
        None => work.join(shown),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactions_take_turns_and_every_phase_gets_one() {
        let changes = |phase| if phase == Phase::Use { 0 } else { 3 };
        let expected = [
            Moment::Change(Phase::Stop, 1),
            Moment::Change(Phase::Start, 1),
            Moment::Change(Phase::Stop, 3),
            Moment::Change(Phase::Start, 3),
            Moment::Change(Phase::Stop, 2),
        ];
        assert_eq!(reactions(changes, 5), expected);
        assert_eq!(reactions(changes, 0), expected[..2]);
        assert_eq!(reactions(|_| 0, 5), []);
    }
}
