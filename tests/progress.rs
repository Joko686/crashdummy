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
    let seen: Vec<(&str, &str, u64, u64, &str)> = events
        .iter()
        .map(|e| {
            let text = |key: &str| e[key].as_str().unwrap();
            let verdict = e.get("verdict").map_or("", |verdict| verdict.as_str().unwrap());
            assert_eq!(e.as_object().unwrap().len(), if verdict.is_empty() { 5 } else { 6 }, "{e}");
            (text("event"), text("name"), e["done"].as_u64().unwrap(), e["total"].as_u64().unwrap(), verdict)
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("started", "test", 0, 2, ""),
            ("step", "baseline", 0, 2, ""),
            ("step", "run-twice", 0, 2, ""),
            ("step", "run-twice", 1, 2, "pass"),
            ("step", "timezone", 1, 2, ""),
            ("step", "timezone", 2, 2, "pass"),
            ("step", "control", 2, 2, ""),
            ("finished", "test", 2, 2, ""),
        ]
    );
    assert!(events[0]["message"].as_str().unwrap().ends_with(r#""a b""#) || cfg!(unix), "{}", events[0]);
    assert_eq!(events[7]["message"], "5.0 of 5 stars: 2 passed");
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

/// Other programs rely on these names. Changing one means raising `schema`.
#[test]
fn the_report_has_exactly_the_documented_fields() {
    let out = Project::new(&[]);
    let bundle = out.dir.join("bundle");
    let (report, _) = Project::with_input().report(
        &["--only", "kill-torn", "--bundle", bundle.to_str().unwrap()],
        &fixture("writes_in_place"),
        &[],
    );
    let docs = include_str!("../docs/json.md");
    let fields = |value: &Value, expected: &[&str]| {
        let mut names: Vec<&str> = value.as_object().unwrap().keys().map(String::as_str).collect();
        let mut expected = expected.to_vec();
        names.sort_unstable();
        expected.sort_unstable();
        assert_eq!(names, expected);
        for name in names {
            assert!(docs.contains(&format!("`{name}`")) || docs.contains(&format!(".{name}`")), "{name}");
        }
    };
    fields(
        &report,
        &[
            "schema",
            "version",
            "command",
            "platform",
            "baseline",
            "rating",
            "checks",
            "notes",
            "bundle",
            "runs",
            "duration_ms",
        ],
    );
    fields(
        &report["baseline"],
        &["runs", "duration_ms", "exit_code", "ready", "writes", "stdout_stable", "problem"],
    );
    fields(&report["rating"], &["stars", "score", "capped", "passed", "warned", "failed", "skipped"]);
    let check = &report["checks"][0];
    fields(
        check,
        &["id", "title", "group", "severity", "verdict", "summary", "findings", "runs", "duration_ms"],
    );
    fields(&check["findings"][0], &["summary", "details", "reproduce", "folder"]);

    assert_eq!(report["schema"], 1);
    assert_eq!(report["bundle"], bundle.to_str().unwrap());
    let folder = std::path::Path::new(check["findings"][0]["folder"].as_str().unwrap());
    assert_eq!(folder, bundle.join("kill-torn-1"));
    assert!(folder.join("README.md").is_file());
    // The copy inside is made to be shared and does not say where it was.
    let inside: Value =
        serde_json::from_str(&std::fs::read_to_string(bundle.join("report.json")).unwrap()).unwrap();
    assert_eq!(
        (&inside["bundle"], &inside["checks"][0]["findings"][0]["folder"]),
        (&Value::Null, &Value::Null)
    );
}
