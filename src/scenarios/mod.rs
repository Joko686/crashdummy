//! The checks. Each lives in its own module; related ones share a file prefix.
//!
//! To add one: create a module with a type that implements [`Scenario`], add it to the
//! list of its group below, and test it against a fixture that has the defect and one
//! that does not (see `crates/fixtures`).

use crate::scenario::Scenario;

mod environment;
mod interruption;
mod paths;
mod repetition;
mod streams;

pub fn all() -> Vec<&'static dyn Scenario> {
    [
        interruption::SCENARIOS,
        repetition::SCENARIOS,
        paths::SCENARIOS,
        environment::SCENARIOS,
        streams::SCENARIOS,
    ]
    .concat()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    #[test]
    fn ids_are_unique_and_labels_fit_the_report() {
        let mut seen = BTreeSet::new();
        for info in super::all().iter().map(|s| s.info()) {
            assert!(seen.insert(info.id), "duplicate id {}", info.id);
            assert!(info.id.chars().all(|c| c.is_ascii_lowercase() || c == '-'), "{}", info.id);
            assert!(info.id.len() <= 14, "{} is too long", info.id);
            assert!(info.title.chars().count() <= 28, "{} is too long", info.title);
            assert!(info.about.ends_with('.'), "{}: about is a sentence", info.id);
        }
    }
}
