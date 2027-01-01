//! User names and folders are not always plain. Everything an app stores goes through them.

use std::path::Path;

use super::Check;
use crate::app::Normal;
use crate::app::bench::{Bench, With};
use crate::app::place::Place;
use crate::error::Result;
use crate::model::{Group, Severity};
use crate::scenario::{Info, Outcome};

pub struct Lives {
    info: Info,
    /// The name of the user's directory, and that of the tested directory.
    home: &'static str,
    work: &'static str,
}

pub const SPACES: Lives = Lives {
    info: Info {
        id: "app-spaces",
        title: "Home with spaces",
        group: Group::App,
        severity: Severity::Major,
        about: "The user and the directory have names with spaces and parentheses; nothing should change.",
    },
    home: "Anna Maria (Home)",
    work: "my project (1)",
};

pub const UNICODE: Lives = Lives {
    info: Info {
        id: "app-unicode",
        title: "Home with umlauts, Chinese",
        group: Group::App,
        severity: Severity::Major,
        about: "The user and the directory have names like Jörg and 项目; nothing should change.",
    },
    home: "Jörg Ødegård",
    work: "Übung 项目",
};

impl Check for Lives {
    fn info(&self) -> Info {
        self.info
    }

    /// Two starts of a new app, so that it also reads what it has written.
    fn run(&self, bench: &Bench, normal: &Normal) -> Result<Outcome> {
        let place = Place::named(&bench.place.outer, Path::new(self.home), Path::new(self.work));
        place.reset(&bench.unused)?;
        for number in ["first", "second"] {
            let cycle = bench.cycle(&place, normal.patience(bench.options), With::EVERYTHING)?;
            if let Some(problem) = cycle.problem(bench.app) {
                let summary = format!("home directory \"{}\", {number} start: the app {problem}", self.home);
                let finding = bench.options.finding(self.info.id, &[], summary, cycle.stderr);
                return Ok(Outcome::fail(problem, vec![finding]));
            }
        }
        Ok(Outcome::pass("started, was used and stopped twice as usual"))
    }
}
