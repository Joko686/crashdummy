//! The interface between the engine and the individual checks.

use crate::context::Context;
use crate::error::Result;
use crate::model::{Finding, Group, Severity, Verdict};

/// Static facts about a check. `id` is what `--only` and `--skip` take; it is public
/// interface and must stay stable.
#[derive(Debug, Clone, Copy)]
pub struct Info {
    pub id: &'static str,
    /// Short label for the report, at most 28 characters.
    pub title: &'static str,
    pub group: Group,
    pub severity: Severity,
    /// One sentence for `--list`: what is done and what is expected.
    pub about: &'static str,
}

/// One check. Implementations hold no state; everything they need is in the context.
pub trait Scenario: Sync {
    fn info(&self) -> Info;

    /// Runs the check. An `Err` means crashdummy itself could not do it; the engine
    /// reports that as skipped, never as a failure of the tested command.
    fn run(&self, ctx: &Context) -> Result<Outcome>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub verdict: Verdict,
    pub summary: String,
    pub findings: Vec<Finding>,
}

impl Outcome {
    pub fn pass(summary: impl Into<String>) -> Self {
        Self::new(Verdict::Pass, summary, Vec::new())
    }

    pub fn skip(reason: impl Into<String>) -> Self {
        Self::new(Verdict::Skip, reason, Vec::new())
    }

    /// Failures and warnings need at least one finding, so there is always something
    /// to reproduce.
    pub fn warn(summary: impl Into<String>, findings: Vec<Finding>) -> Self {
        debug_assert!(!findings.is_empty());
        Self::new(Verdict::Warn, summary, findings)
    }

    pub fn fail(summary: impl Into<String>, findings: Vec<Finding>) -> Self {
        debug_assert!(!findings.is_empty());
        Self::new(Verdict::Fail, summary, findings)
    }

    fn new(verdict: Verdict, summary: impl Into<String>, findings: Vec<Finding>) -> Self {
        Outcome { verdict, summary: summary.into(), findings }
    }
}
