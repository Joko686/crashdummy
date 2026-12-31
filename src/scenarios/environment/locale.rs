//! Other languages and number formats.

use super::variants::{Settings, run_each};
use crate::context::Context;
use crate::error::Result;
use crate::model::{Group, Severity};
use crate::scenario::{Info, Outcome, Scenario};

pub(super) struct Locale;

const ID: &str = "locale";

/// Plain ASCII rules, a decimal comma, and a dotless i that breaks case conversion.
const WANTED: [&str; 3] = ["C", "de_DE.UTF-8", "tr_TR.UTF-8"];

impl Scenario for Locale {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "Other locale settings",
            group: Group::Environment,
            severity: Severity::Minor,
            about: "Runs the command with C, German and Turkish locale variables; it should not fail.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let names = available()?;
        let runs: Vec<Settings> = names
            .iter()
            .map(|name| ["LC_ALL", "LC_NUMERIC", "LANG"].map(|key| (key, name.clone())).to_vec())
            .collect();
        let mut tested = format!("locale {}", names.join(", "));
        if cfg!(windows) {
            tested += " (variables only; most Windows programs use the system settings instead)";
        } else if names.len() < WANTED.len() {
            tested += " (the other test locales are not installed)";
        }
        run_each(ctx, ID, &runs, &tested)
    }
}

#[cfg(windows)]
fn available() -> Result<Vec<String>> {
    Ok(WANTED.map(str::to_owned).to_vec())
}

/// The wanted locales that `locale -a` lists, spelled as it lists them. A locale that
/// is not installed would silently behave like `C`.
#[cfg(unix)]
fn available() -> Result<Vec<String>> {
    use crate::resolve::resolve_program;
    use crate::runner::{self, Env, Program, RunSpec, Stdin, Stdout};
    use std::path::Path;

    let Some(path) = resolve_program("locale", Path::new("/")) else {
        return Ok(vec!["C".to_owned()]);
    };
    let listed = runner::run(&RunSpec {
        program: Program::Direct { path, args: vec!["-a".into()] },
        dir: "/".into(),
        env: Env::default(),
        stdin: Stdin::Null,
        stdout: Stdout::Capture,
        kill_after: None,
        timeout: std::time::Duration::from_secs(10),
    })?;
    Ok(installed(&String::from_utf8_lossy(&listed.stdout)))
}

#[cfg_attr(windows, allow(dead_code))]
fn installed(listed: &str) -> Vec<String> {
    let plain = |name: &str| name.to_ascii_lowercase().replace('-', "");
    WANTED
        .iter()
        .filter_map(|wanted| {
            // `C` exists everywhere, listed or not.
            if *wanted == "C" {
                return Some("C".to_owned());
            }
            listed.lines().map(str::trim).find(|name| plain(name) == plain(wanted)).map(str::to_owned)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_spelling_of_the_system() {
        assert_eq!(installed("C\nPOSIX\nde_DE.utf8\n"), ["C", "de_DE.utf8"]);
        assert_eq!(installed("tr_TR.UTF-8\nde_DE.ISO8859-1\n"), ["C", "tr_TR.UTF-8"]);
    }
}
