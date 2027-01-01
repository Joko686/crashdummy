//! The checks for `--app`. Each implements [`Check`], like the ones for commands implement
//! [`Scenario`](crate::scenario::Scenario).

use super::Normal;
use super::bench::Bench;
use crate::error::Result;
use crate::scenario::{Info, Outcome};

mod crash;
mod places;
mod stop;
mod twice;

pub trait Check: Sync {
    fn info(&self) -> Info;

    /// An `Err` means that crashdummy itself could not do it.
    fn run(&self, bench: &Bench, normal: &Normal) -> Result<Outcome>;
}

pub const ALL: &[&dyn Check] =
    &[&crash::Restarts, &crash::KeepsData, &stop::Stops, &twice::Twice, &places::SPACES, &places::UNICODE];
