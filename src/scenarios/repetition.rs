//! Running the command more than once.

mod double_start;
mod run_twice;

use crate::scenario::Scenario;

pub(super) const SCENARIOS: &[&dyn Scenario] = &[&run_twice::RunTwice, &double_start::DoubleStart];
