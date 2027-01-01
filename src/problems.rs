//! Collects distinct problems over many attempts of the same check.

use crate::evidence::Seen;
use crate::model::Finding;
use crate::options::{KillAt, Options};

/// More different problems than this only make the report longer.
const DISTINCT: usize = 4;
/// After this many bad attempts the verdict is clear.
const ATTEMPTS: usize = 3;

#[derive(Default)]
pub struct Problems {
    found: Vec<(Problem, usize)>,
    /// Attempts that showed at least one problem.
    attempts: usize,
}

pub struct Problem {
    /// What makes it the same problem again, e.g. the path of the file.
    pub key: String,
    pub summary: String,
    pub details: Vec<String>,
    /// When it was killed. Empty if it was not.
    pub moments: Vec<KillAt>,
    /// For `--bundle`: what the first such attempt showed.
    pub seen: Seen,
}

impl Problems {
    /// Records everything that a single attempt showed.
    pub fn attempt(&mut self, shown: Vec<Problem>) {
        if shown.is_empty() {
            return;
        }
        self.attempts += 1;
        for problem in shown {
            if let Some((known, seen)) = self.found.iter_mut().find(|(p, _)| p.key == problem.key) {
                known.moments.extend(problem.moments);
                *seen += 1;
            } else if self.found.len() < DISTINCT {
                self.found.push((problem, 1));
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.found.is_empty()
    }

    pub fn attempts(&self) -> usize {
        self.attempts
    }

    pub fn is_clear(&self) -> bool {
        self.attempts >= ATTEMPTS || self.found.len() >= DISTINCT
    }

    /// The findings, each with a line that says how often it was seen; `of` completes
    /// that line, e.g. `8 kills`.
    pub fn findings(self, options: &Options, id: &str, of: &str) -> Vec<Finding> {
        let finding = |(mut problem, seen): (Problem, usize)| {
            problem.details.push(format!("seen in {seen} of {of}"));
            let moments = repeatable(problem.moments);
            let extra: &[&str] = if moments.is_empty() { &[] } else { &["--kill-at", &moments] };
            let mut finding = options.finding(id, extra, problem.summary, problem.details);
            if let Some(evidence) = &mut finding.evidence {
                evidence.seen = problem.seen;
            }
            finding
        };
        self.found.into_iter().map(finding).collect()
    }
}

/// The moments for `--kill-at`. A process is never equally fast twice, so a single moment
/// at the edge of a write may miss it next time. Several moments that all hit are safe
/// enough; a lonely one gets neighbours, most of them later, because a write that has
/// begun goes on for a while.
fn repeatable(mut moments: Vec<KillAt>) -> String {
    moments.sort_unstable();
    moments.dedup();
    if let [at] = moments[..] {
        let around = [at.millis.saturating_sub(1), at.millis, at.millis + 1, at.millis + 3, at.millis + 8];
        moments = around.map(|millis| KillAt { millis, ..at }).to_vec();
        moments.dedup();
    }
    moments.iter().map(KillAt::to_string).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(millis: u64) -> KillAt {
        KillAt { phase: None, millis }
    }

    fn shown(key: &str, moment: u64) -> Problem {
        Problem {
            key: key.into(),
            summary: key.into(),
            details: Vec::new(),
            moments: vec![at(moment)],
            seen: Seen::default(),
        }
    }

    #[test]
    fn counts_the_same_problem_once_and_stops_when_it_is_clear() {
        let mut problems = Problems::default();
        problems.attempt(Vec::new());
        assert!(problems.is_empty() && problems.attempts() == 0);
        problems.attempt(vec![shown("a", 5), shown("b", 5)]);
        problems.attempt(vec![shown("a", 9)]);
        assert!(!problems.is_clear());
        problems.attempt(vec![shown("a", 7)]);
        assert!(problems.is_clear());
        assert_eq!(problems.found.len(), 2);
        assert_eq!(problems.found[0].1, 3);
        assert_eq!(problems.found[0].0.moments, [5, 9, 7].map(at));
    }

    #[test]
    fn the_number_of_findings_is_limited() {
        let mut problems = Problems::default();
        problems.attempt((0..9).map(|n| shown(&n.to_string(), 1)).collect());
        assert!(problems.is_clear());
        assert_eq!(problems.found.len(), DISTINCT);
    }

    #[test]
    fn a_lonely_moment_is_repeated_with_its_neighbours() {
        assert_eq!(repeatable(Vec::new()), "");
        assert_eq!(repeatable(vec![at(43)]), "42,43,44,46,51");
        assert_eq!(repeatable(vec![at(0)]), "0,1,3,8");
        assert_eq!(repeatable([60, 20, 20].map(at).to_vec()), "20,60");
        let stop = KillAt { phase: Some(crate::options::Phase::Stop), millis: 5 };
        assert_eq!(repeatable(vec![stop]), "stop+4,stop+5,stop+6,stop+8,stop+13");
    }
}
