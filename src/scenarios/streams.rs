//! Pipes and terminals: what the command reads from and prints to.

mod closed_stdin;
mod closed_stdout;

use crate::scenario::Scenario;

pub(super) const SCENARIOS: &[&dyn Scenario] = &[&closed_stdout::ClosedStdout, &closed_stdin::ClosedStdin];
