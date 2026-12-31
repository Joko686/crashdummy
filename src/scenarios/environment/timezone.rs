//! Clocks far ahead of and far behind UTC.
//!
//! No spelling of `TZ` is understood everywhere, so it depends on the system:
//! - Unix: IANA names. The C library, Go, Java and ICU (Node) all read them; a POSIX
//!   string would leave the last three at UTC. Without a time zone database the names
//!   would mean UTC, so POSIX strings are used then.
//! - Windows: POSIX strings (`abc-14`, where minus means ahead of UTC). The Microsoft
//!   C runtime reads only these and takes an IANA name for nonsense. Runtimes that
//!   ignore `TZ` on Windows are not affected by either spelling.

use super::variants::{Settings, run_each};
use crate::context::Context;
use crate::error::Result;
use crate::model::{Group, Severity};
use crate::scenario::{Info, Outcome, Scenario};

pub(super) struct Timezone;

const ID: &str = "timezone";

/// UTC+14 and UTC-12, so that the date differs between the two at any time of day.
const POSIX: [&str; 2] = ["AHD-14", "BHD12"];

impl Scenario for Timezone {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "Other time zone",
            group: Group::Environment,
            severity: Severity::Minor,
            about: "Runs the command with TZ far ahead of and behind UTC; it should not fail.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let zones = zones();
        let runs: Vec<Settings> = zones.iter().map(|&zone| vec![("TZ", zone.to_owned())]).collect();
        run_each(ctx, ID, &runs, &format!("TZ={}", zones.join(" and TZ=")))
    }
}

fn zones() -> [&'static str; 2] {
    // The sign in `Etc/GMT+12` is reversed too: it is twelve hours behind UTC.
    let named = ["Pacific/Kiritimati", "Etc/GMT+12"];
    let database = std::path::Path::new("/usr/share/zoneinfo");
    if cfg!(unix) && named.iter().all(|zone| database.join(zone).is_file()) { named } else { POSIX }
}
