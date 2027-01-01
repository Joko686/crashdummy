//! Helpers for the integration tests: fixture programs, throwaway projects, and the
//! crashdummy binary itself.
#![allow(dead_code)] // Every test file uses a different part of this.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::Value;

/// Path of a fixture program from `crates/fixtures/src/bin`, built on first use.
pub fn fixture(name: &str) -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    let dir = BUILT.get_or_init(|| {
        // target/<profile>/deps/<this test>
        let test = std::env::current_exe().unwrap();
        let target = test.ancestors().nth(3).unwrap().to_owned();
        let status = Command::new(env!("CARGO"))
            .args(["build", "--quiet", "--package", "fixtures", "--target-dir"])
            .arg(&target)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .status()
            .unwrap();
        assert!(status.success(), "building the fixtures failed");
        target.join("debug")
    });
    let path = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    assert!(path.is_file(), "no fixture {}", path.display());
    path
}

/// A directory with files for the tested command. Removed on drop.
pub struct Project {
    pub dir: PathBuf,
}

impl Project {
    pub fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("crashdummy-test-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let project = Project { dir };
        for (name, content) in files {
            let path = project.dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        project
    }

    /// Ten short lines in `in.txt`, the input of most fixtures.
    pub fn with_input() -> Self {
        let lines: String = (0..10).map(|n| format!("line {n}\n")).collect();
        Self::new(&[("in.txt", &lines)])
    }

    /// Runs `crashdummy <options> -- <program> <args>` in this directory.
    pub fn crashdummy(&self, options: &[&str], program: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_crashdummy"))
            .args(options)
            .arg("--")
            .arg(program)
            .args(args)
            .current_dir(&self.dir)
            .output()
            .unwrap()
    }

    /// The same with `--json`, parsed, plus the exit code.
    pub fn report(&self, options: &[&str], program: &Path, args: &[&str]) -> (Value, i32) {
        let mut all = vec!["--json"];
        all.extend(options);
        let output = self.crashdummy(&all, program, args);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let report = serde_json::from_str(&stdout).unwrap_or_else(|error| {
            panic!(
                "no JSON ({error}), {}\nstdout: {stdout}\nstderr: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            )
        });
        (report, output.status.code().unwrap())
    }

    /// Runs a single check against a fixture and returns its part of the report.
    pub fn check(&self, id: &str, fixture_name: &str, args: &[&str]) -> Value {
        let (report, _) = self.report(&["--only", id], &fixture(fixture_name), args);
        assert_eq!(report["baseline"]["problem"], Value::Null, "{report:#}");
        assert_eq!(report["checks"].as_array().map(Vec::len), Some(1), "{report:#}");
        report["checks"][0].clone()
    }

    pub fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
