//! What the command prints is a result as well.

mod common;

use common::{Project, fixture};

#[test]
fn a_wrong_result_on_stdout_is_noticed() {
    let project = Project::new(&[]);
    for id in ["path-spaces", "no-home"] {
        let check = project.check(id, "prints_total", &[]);
        assert_eq!(check["verdict"], "warn", "{check:#}");
        let summary = check["findings"][0]["summary"].as_str().unwrap();
        assert!(summary.contains("stdout line 2: \"total: NaN\" instead of \"total: 42\""), "{summary}");
    }
    for id in ["path-unicode", "stdin-closed"] {
        assert_eq!(project.check(id, "prints_total", &[])["verdict"], "pass");
    }
    let check = project.check("timezone", "prints_total", &[]);
    assert_eq!(check["verdict"], "pass", "{check:#}");
    assert!(check["summary"].as_str().unwrap().contains("other output"), "{check:#}");
}

#[test]
fn output_that_always_differs_is_not_compared() {
    let options = ["--only", "path-spaces,no-home"];
    let (report, code) = Project::new(&[]).report(&options, &fixture("prints_total"), &["clock"]);
    assert_eq!(code, 0, "{report:#}");
    assert_eq!(report["rating"]["stars"], 5.0, "{report:#}");
    assert!(report["notes"].to_string().contains("not compared"), "{report:#}");
}
