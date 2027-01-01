//! The result model. `--json` prints exactly this; the terminal, HTML, SVG and badge
//! output are all rendered from it.

use serde::Serialize;

use crate::evidence::Evidence;

pub const SCHEMA: u32 = 1;

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// Raised when a field changes its meaning or disappears.
    pub schema: u32,
    pub version: &'static str,
    /// The tested command, one string per argument.
    pub command: Vec<String>,
    /// For example `windows-x86_64`.
    pub platform: String,
    pub baseline: BaselineReport,
    /// Missing when the command could not be scored; `baseline.problem` or a note says why.
    pub rating: Option<Rating>,
    pub checks: Vec<CheckReport>,
    pub notes: Vec<String>,
    /// The directory that `--bundle` has written, as an absolute path.
    pub bundle: Option<String>,
    /// How often the command was really started.
    pub runs: u32,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BaselineReport {
    pub runs: u32,
    /// Median duration of an undisturbed run.
    pub duration_ms: u64,
    pub exit_code: Option<i32>,
    /// With `--app`: what showed that it was ready. The duration is the time until then.
    pub ready: Option<String>,
    /// Files and directories that the command creates or changes.
    pub writes: usize,
    /// Did every baseline run print the same to stdout?
    pub stdout_stable: bool,
    /// Why the command cannot be rated: it fails, hangs or is not deterministic.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Rating {
    /// 0 to 5 in half steps.
    pub stars: f32,
    /// Weighted share of passed checks, 0 to 1.
    pub score: f32,
    /// A failed critical check limited the stars.
    pub capped: bool,
    pub passed: usize,
    pub warned: usize,
    pub failed: usize,
    pub skipped: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckReport {
    pub id: &'static str,
    pub title: &'static str,
    pub group: Group,
    pub severity: Severity,
    pub verdict: Verdict,
    /// One line: what was observed, or why the check was skipped.
    pub summary: String,
    pub findings: Vec<Finding>,
    pub runs: u32,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// One line: what went wrong.
    pub summary: String,
    /// Supporting lines, e.g. affected files or the end of stderr.
    pub details: Vec<String>,
    /// A command line that shows the problem again.
    pub reproduce: String,
    /// Its folder in the bundle, as an absolute path.
    pub folder: Option<String>,
    /// For `--bundle`; only collected with that option.
    #[serde(skip)]
    pub evidence: Option<Evidence>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Pass,
    /// Questionable but possibly intended. Counts half.
    Warn,
    Fail,
    /// Not run or not conclusive on this machine. Never counts as passed.
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Minor,
    Major,
    /// Can lose or corrupt data. A failure limits the rating to three stars.
    Critical,
}

/// Sections of the report, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Interruption,
    Repetition,
    Paths,
    Environment,
    Streams,
    /// Programs that keep running, tested with `--app`.
    App,
}

impl Severity {
    pub fn weight(self) -> f32 {
        match self {
            Severity::Minor => 1.0,
            Severity::Major => 2.0,
            Severity::Critical => 3.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Severity::Minor => "minor",
            Severity::Major => "major",
            Severity::Critical => "critical",
        }
    }
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Warn => "warn",
            Verdict::Fail => "FAIL",
            Verdict::Skip => "skip",
        }
    }
}

impl Group {
    pub const ALL: [Group; 6] = [
        Group::Interruption,
        Group::Repetition,
        Group::Paths,
        Group::Environment,
        Group::Streams,
        Group::App,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::Interruption => "Interruption",
            Group::Repetition => "Repetition",
            Group::Paths => "Paths",
            Group::Environment => "Environment",
            Group::Streams => "Streams",
            Group::App => "App",
        }
    }
}
