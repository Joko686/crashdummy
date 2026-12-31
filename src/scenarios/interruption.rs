//! Killing the command in the middle of its work.

pub(super) mod accepted;
pub(super) mod problems;
mod recover;
mod strike;
mod torn;

use crate::scenario::Scenario;

pub(super) const SCENARIOS: &[&dyn Scenario] = &[&torn::Torn, &recover::Recover];
