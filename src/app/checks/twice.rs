use std::time::{Duration, Instant};

use super::Check;
use crate::app::Normal;
use crate::app::bench::{Bench, With};
use crate::app::facts::Facts;
use crate::context::describe_exit;
use crate::error::{Error, Result};
use crate::evidence::{Run, Seen};
use crate::interrupt;
use crate::model::{Group, Severity};
use crate::runner::Exit;
use crate::scenario::{Info, Outcome};

/// Starts a second instance while the first one is running.
pub struct Twice;

const ID: &str = "app-twice";

impl Check for Twice {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "Started twice",
            group: Group::App,
            severity: Severity::Major,
            about: "Starts it again while it is running; the first one should go on, and no data get lost.",
        }
    }

    fn run(&self, bench: &Bench, normal: &Normal) -> Result<Outcome> {
        let place = &bench.place;
        let patience = normal.patience(bench.options);
        place.reset(&normal.used)?;
        let mut first = bench.start(place)?;
        if first.until_ready(patience)?.problem(&bench.app.ready).is_some() || !first.settle()? {
            return Ok(Outcome::skip("it did not get ready again like in the first runs"));
        }
        let mut second = bench.start_another(place)?;
        // A second one that gives way does so soon. Nothing else shows for sure what it does:
        // a port, for example, is already open.
        let longest = (normal.ready * 2).max(Duration::from_secs(1)).min(patience);
        let begun = Instant::now();
        while !second.has_ended()? && begun.elapsed() < longest {
            if interrupt::requested() {
                return Err(Error::Interrupted);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let gave_way = second.app.exit()?.filter(|_| begun.elapsed() < longest);
        let (out, tail) = (second.finished(gave_way.unwrap_or(Exit::Killed)), second.stderr_tail(3));
        let crash = gave_way.and_then(|_| crate::crash::signature(&out));
        if gave_way.is_some() {
            second.app.kill()?;
        } else {
            second.stop(bench.app.stop_timeout)?;
        }
        let first_gone = first.has_ended()?;
        let first_exit = first.app.exit()?;
        let first_out = first.finished(first_exit.unwrap_or(Exit::Killed));
        if first_gone {
            first.app.kill()?;
        } else {
            first.stop(bench.app.stop_timeout)?;
        }
        bench.check()?;
        let damages = normal.expected.damages(&Facts::read(place, &bench.options.ignore));
        let restart = bench.cycle(place, patience, With::NOTHING)?.problem(bench.app);

        let finding = |what: &str, details: Vec<String>| {
            let mut finding =
                bench.options.finding(ID, &[], format!("with a second instance: {what}"), details);
            if let Some(evidence) = &mut finding.evidence {
                let runs =
                    vec![Run::new("the first instance", &first_out), Run::new("the second instance", &out)];
                evidence.seen = Seen { runs, ..Seen::default() };
            }
            vec![finding]
        };
        if first_gone {
            let exit = first_exit.map(|exit| format!(": it {}", describe_exit(exit))).unwrap_or_default();
            let what = "the first one ended";
            return Ok(Outcome::fail(what, finding(&format!("{what}{exit}"), tail)));
        }
        if let Some(problem) = restart {
            let what = format!("afterwards, the app {problem}");
            return Ok(Outcome::fail(what.clone(), finding(&what, tail)));
        }
        if let Some(damage) = damages.iter().find(|damage| damage.serious) {
            let what = format!("{} {}", damage.path, damage.what);
            return Ok(Outcome::fail(what.clone(), finding(&what, tail)));
        }
        if let Some(crash) = crash {
            let what = format!("the second one ended with a crash: {crash}");
            return Ok(Outcome::warn(what.clone(), finding(&what, tail)));
        }
        Ok(Outcome::pass(match gave_way {
            Some(_) => "the second one ended by itself, and the first one went on",
            None => "both ran at the same time without harm",
        }))
    }
}
