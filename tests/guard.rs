//! The protection of everything outside the test directory, and ending apps completely.

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{Project, fixture};
use crashdummy::app::guard::Guard;
use crashdummy::app::process::{App, Launch};
use crashdummy::runner::{Env, Exit};

/// A directory for the app, and one with settings that it must not change.
struct Setup {
    project: Project,
    guard: Guard,
}

impl Setup {
    fn new() -> Self {
        let project = Project::new(&[("real/settings.json", r#"{"theme":"dark"}"#)]);
        let guard = Guard::new(&project.dir.join("app"), &[project.dir.join("real")]).unwrap();
        Setup { project, guard }
    }

    fn start(&self, program: &Path, args: &[PathBuf]) -> App {
        let launch = Launch {
            path: program.to_owned(),
            args: args.iter().map(Into::into).collect(),
            dir: self.project.dir.join("app"),
            env: Env::default(),
        };
        App::start(&launch, &self.guard).unwrap()
    }
}

fn wait_for(what: &str, mut condition: impl FnMut() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(started.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn printed(app: &App) -> String {
    String::from_utf8_lossy(&app.output().0).into_owned()
}

#[test]
fn settings_outside_the_test_directory_stay_byte_identical() {
    let setup = Setup::new();
    let settings = setup.project.dir.join("real/settings.json");
    let before = std::fs::read(&settings).unwrap();
    let mut app = setup.start(&fixture("writes_outside"), std::slice::from_ref(&settings));
    wait_for("the app did not finish writing", || printed(&app).contains("done"));
    let said = printed(&app);
    app.kill().unwrap();
    for action in ["change", "delete", "create"] {
        assert!(said.contains(&format!("{action} refused")), "{said}");
    }
    // Apps may look at the rest of the system, or hardly any would start.
    assert!(said.contains("read worked"), "{said}");
    assert_eq!(std::fs::read(&settings).unwrap(), before);
    assert_eq!(std::fs::read_dir(setup.project.dir.join("real")).unwrap().count(), 1);
}

#[test]
fn the_test_directory_can_be_written_to() {
    let setup = Setup::new();
    let file = setup.project.dir.join("app/settings.json");
    std::fs::write(&file, "old").unwrap();
    let mut app = setup.start(&fixture("writes_outside"), std::slice::from_ref(&file));
    wait_for("the app did not finish writing", || printed(&app).contains("done"));
    app.kill().unwrap();
    assert!(!file.exists(), "{}", printed(&app));
    assert_eq!(std::fs::read(file.with_extension("new")).unwrap(), b"x");
}

#[test]
fn a_directory_that_stays_open_to_the_app_is_noticed() {
    let project = Project::new(&[]);
    // The test directory itself stands for a place where the protection does not work.
    let app = project.dir.join("app");
    let error = Guard::new(&app, std::slice::from_ref(&app)).unwrap_err().to_string();
    assert!(error.contains("cannot be protected") && error.contains("could still write"), "{error}");
}

#[test]
fn nothing_of_an_app_is_left_after_a_kill() {
    let setup = Setup::new();
    let mut app = setup.start(&fixture("leaves_child"), &[]);
    wait_for("the app did not end", || app.exit().unwrap().is_some());
    assert_eq!(app.exit().unwrap(), Some(Exit::Code(0)));
    let running = app.running();
    assert!(running.len() == 1 && running[0].starts_with("leaves_child"), "{running:?}");
    app.kill().unwrap();
    assert_eq!(app.running(), [""; 0]);
    let tick = setup.project.dir.join("app/tick.txt");
    let first = std::fs::read(&tick).unwrap();
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(first, std::fs::read(&tick).unwrap(), "the child is still running");
}

#[test]
#[cfg(target_os = "linux")]
fn a_child_in_its_own_session_is_found_as_well() {
    let setup = Setup::new();
    let args = ["-c", "setsid sleep 50 & sleep 0.3"].map(PathBuf::from);
    let mut app = setup.start(Path::new("/bin/sh"), &args);
    wait_for("the shell did not end", || app.exit().unwrap().is_some());
    assert_eq!(app.running(), ["sleep"]);
    app.kill().unwrap();
    assert_eq!(app.running(), [""; 0]);
}
