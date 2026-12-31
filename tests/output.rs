//! Colour and the behaviour of the streams of crashdummy itself.

mod common;

use common::{Project, fixture};

/// One quick check is enough here.
const QUICK: [&str; 2] = ["--only", "run-twice"];

#[test]
fn a_pipe_gets_no_colour_unless_asked() {
    let project = Project::with_input();
    let program = fixture("good_atomic");
    let output = project.crashdummy(&QUICK, &program, &[]);
    assert!(!output.stdout.contains(&0x1b));
    assert!(output.stderr.is_empty(), "progress belongs on a terminal only: {output:?}");
    let output = project.crashdummy(&["--only", "run-twice", "--color", "always"], &program, &[]);
    assert!(output.stdout.contains(&0x1b));
    let output = project.crashdummy(&["--only", "run-twice", "--ascii"], &program, &[]);
    assert!(output.stdout.is_ascii(), "{}", String::from_utf8_lossy(&output.stdout));
}

#[test]
fn messages_do_not_show_the_temporary_path() {
    let project = Project::new(&[]);
    let output = project.crashdummy(&["--only", "read-only"], &fixture("prints_path_on_error"), &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("<sandbox>"), "{stdout}");
    assert!(!stdout.contains("/w/") && !stdout.contains(r"\w\"), "{stdout}");
}
