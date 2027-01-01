//! `--progress json`.

mod common;

use common::{Project, fixture};
use serde_json::Value;

/// The progress lines; everything else on stderr is a mistake here.
fn events(stderr: &[u8]) -> Vec<Value> {
    let text = String::from_utf8(stderr.to_vec()).unwrap();
    text.lines().map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"))).collect()
}

#[test]
fn every_check_is_announced_and_the_report_stays_on_stdout() {
    let options = ["--json", "--progress", "json", "--only", "run-twice,timezone"];
    let output = Project::with_input().crashdummy(&options, &fixture("good_atomic"), &["a b"]);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let events = events(&output.stderr);
    let seen: Vec<(&str, &str, u64, u64)> = events
        .iter()
        .map(|e| {
            assert_eq!(e.as_object().unwrap().len(), 5, "{e}");
            let text = |key: &str| e[key].as_str().unwrap();
            (text("event"), text("name"), e["done"].as_u64().unwrap(), e["total"].as_u64().unwrap())
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("started", "test", 0, 2),
            ("step", "baseline", 0, 2),
            ("step", "run-twice", 0, 2),
            ("step", "timezone", 1, 2),
            ("step", "control", 2, 2),
            ("finished", "test", 2, 2),
        ]
    );
    assert!(events[0]["message"].as_str().unwrap().ends_with(r#""a b""#) || cfg!(unix), "{}", events[0]);
    assert_eq!(events[5]["message"], "5.0 of 5 stars: 2 passed");
    assert_eq!(report["rating"]["stars"], 5.0);
}

#[test]
fn a_test_without_a_rating_says_why() {
    let output =
        Project::new(&[]).crashdummy(&["--json", "--progress", "json"], &fixture("exits_with"), &["7"]);
    let last = events(&output.stderr).pop().unwrap();
    assert_eq!((&last["event"], &last["done"]), (&"finished".into(), &0.into()));
    assert!(last["message"].as_str().unwrap().contains("exited with code 7"), "{last}");
}
