//! Turns check results into stars.

use crate::model::{CheckReport, Group, Rating, Severity, Verdict};

/// A program that can lose data gets at most this many stars.
const CRITICAL_CAP: f32 = 3.0;

/// Pass counts fully, warn half, fail nothing, each weighted by severity. Skipped checks
/// are left out. Stars are rounded down to half steps, so five stars mean no complaint.
/// Returns `None` when every check was skipped.
pub fn rate(checks: &[CheckReport]) -> Option<Rating> {
    let count = |verdict| checks.iter().filter(|c| c.verdict == verdict).count();
    let score = share(checks.iter())?;
    let uncapped = (score * 10.0).floor() / 2.0;
    let critical = checks.iter().any(|c| c.verdict == Verdict::Fail && c.severity == Severity::Critical);
    let capped = critical && uncapped > CRITICAL_CAP;
    Some(Rating {
        stars: if capped { CRITICAL_CAP } else { uncapped },
        score,
        capped,
        passed: count(Verdict::Pass),
        warned: count(Verdict::Warn),
        failed: count(Verdict::Fail),
        skipped: count(Verdict::Skip),
    })
}

/// The same share for one group, or `None` if nothing in it was conclusive.
pub fn group_score(checks: &[CheckReport], group: Group) -> Option<f32> {
    share(checks.iter().filter(|c| c.group == group))
}

fn share<'a>(checks: impl Iterator<Item = &'a CheckReport>) -> Option<f32> {
    let mut earned = 0.0;
    let mut possible = 0.0;
    for check in checks {
        let weight = check.severity.weight();
        earned += match check.verdict {
            Verdict::Pass => weight,
            Verdict::Warn => weight / 2.0,
            Verdict::Fail => 0.0,
            Verdict::Skip => continue,
        };
        possible += weight;
    }
    (possible > 0.0).then_some(earned / possible)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(severity: Severity, verdict: Verdict) -> CheckReport {
        CheckReport {
            id: "x",
            title: "x",
            group: Group::Paths,
            severity,
            verdict,
            summary: String::new(),
            findings: Vec::new(),
            runs: 1,
            duration_ms: 0,
        }
    }

    #[test]
    fn all_passed_is_five_stars() {
        let rating = rate(&[check(Severity::Critical, Verdict::Pass), check(Severity::Minor, Verdict::Pass)]);
        assert_eq!(rating.unwrap().stars, 5.0);
    }

    #[test]
    fn a_single_warning_costs_the_fifth_star() {
        let mut checks = vec![check(Severity::Critical, Verdict::Pass); 20];
        checks.push(check(Severity::Minor, Verdict::Warn));
        assert_eq!(rate(&checks).unwrap().stars, 4.5);
    }

    #[test]
    fn a_critical_failure_caps_the_rating() {
        let mut checks = vec![check(Severity::Major, Verdict::Pass); 20];
        checks.push(check(Severity::Critical, Verdict::Fail));
        let rating = rate(&checks).unwrap();
        assert_eq!(rating.stars, 3.0);
        assert!(rating.capped);
    }

    #[test]
    fn skipped_checks_neither_help_nor_hurt() {
        let checks = [check(Severity::Major, Verdict::Pass), check(Severity::Critical, Verdict::Skip)];
        let rating = rate(&checks).unwrap();
        assert_eq!((rating.stars, rating.skipped), (5.0, 1));
        assert!(rate(&[check(Severity::Major, Verdict::Skip)]).is_none());
        assert!(rate(&[]).is_none());
    }

    #[test]
    fn all_failed_is_zero_stars() {
        assert_eq!(rate(&[check(Severity::Major, Verdict::Fail)]).unwrap().stars, 0.0);
    }
}
