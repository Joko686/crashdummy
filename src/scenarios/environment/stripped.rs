//! Fewer variables than usual, as under cron, a service manager or in a container.

use std::ffi::{OsStr, OsString};

use crate::context::{Context, describe_exit};
use crate::error::Result;
use crate::model::{Group, Severity, Verdict};
use crate::runner::{Env, Exit};
use crate::scenario::{Info, Outcome, Scenario};
use crate::scenarios::paths::{compare, confirmed_output, evidence, said_something};

pub(super) struct NoHome;
pub(super) struct MinEnv;

/// What a process needs to start, apart from the temp variables that every run gets.
const ESSENTIAL: &[&str] = if cfg!(windows) {
    &["PATH", "PATHEXT", "ComSpec", "SystemRoot", "SystemDrive", "windir"]
} else {
    &["PATH"]
};

impl Scenario for NoHome {
    fn info(&self) -> Info {
        Info {
            id: "no-home",
            title: "No home directory",
            group: Group::Environment,
            severity: Severity::Major,
            about: "Removes HOME, USERPROFILE and XDG_*; the command should work, or at least say what it lacks.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let mut names: Vec<OsString> =
            std::env::vars_os().map(|(name, _)| name).filter(|name| is_home(name)).collect();
        names.sort();
        if names.is_empty() {
            return Ok(Outcome::skip("no home directory variables are set here, so none can be removed"));
        }
        let list: Vec<_> = names.iter().map(|name| name.to_string_lossy()).collect();
        let detail = format!("removed: {}", list.join(", "));
        let change = |env: &mut Env| {
            for name in &names {
                env.remove(name);
            }
        };
        run_without(ctx, self.info().id, change, "the home directory variables", detail)
    }
}

impl Scenario for MinEnv {
    fn info(&self) -> Info {
        Info {
            id: "min-env",
            title: "Almost empty environment",
            group: Group::Environment,
            severity: Severity::Minor,
            about: "Keeps only PATH, temp and system variables; the command should work, or at least say what it lacks.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        let kept: Vec<(&str, OsString)> =
            ESSENTIAL.iter().filter_map(|&name| Some((name, std::env::var_os(name)?))).collect();
        // `ctx.spec` adds its own variables, which survive the clearing.
        let spec = ctx.spec(&ctx.baseline.reference)?;
        let mut names: Vec<String> =
            spec.env.set.iter().map(|(name, _)| name.to_string_lossy().into_owned()).collect();
        names.extend(kept.iter().map(|(name, _)| (*name).to_owned()));
        let detail = format!("removed every variable except: {}", names.join(", "));
        let change = |env: &mut Env| {
            env.clear = true;
            for (name, value) in &kept {
                env.set(name, value);
            }
        };
        run_without(ctx, self.info().id, change, "most environment variables", detail)
    }
}

/// Variable names are case-insensitive on Windows.
fn is_home(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    let name = if cfg!(windows) { name.to_uppercase() } else { name.into_owned() };
    ["HOME", "USERPROFILE", "HOMEDRIVE", "HOMEPATH"].contains(&name.as_str()) || name.starts_with("XDG_")
}

/// Saying why it cannot go on is acceptable here; anything else that differs from the
/// baseline is judged like a moved directory.
fn run_without(
    ctx: &Context,
    id: &str,
    change: impl Fn(&mut Env),
    what: &str,
    detail: String,
) -> Result<Outcome> {
    let sandbox = ctx.sandbox()?;
    let mut spec = ctx.spec(&sandbox)?;
    change(&mut spec.env);
    let run = ctx.run(&spec)?;
    let judgement = ctx.judge(&sandbox, &run)?;
    let output = confirmed_output(ctx, &sandbox, &run, || {
        let sandbox = ctx.sandbox()?;
        let mut spec = ctx.spec(&sandbox)?;
        change(&mut spec.env);
        let run = ctx.run(&spec)?;
        Ok((sandbox, run))
    })?;
    ctx.discard(&sandbox);

    let (problem, only_output) = match (judgement.problem(), output) {
        (Some(problem), _) => (problem, false),
        (None, Some(change)) => (change, true),
        (None, None) => return Ok(Outcome::pass(format!("works without {what}"))),
    };
    let refused = !judgement.exit_ok
        && judgement.crash.is_none()
        && matches!(run.exit, Exit::Code(code) if code != 0)
        && said_something(&run);
    let mut details = evidence(&judgement, &run);
    details.push(detail);
    let finding = ctx.finding(id, &[], format!("without {what}: {problem}"), details);
    Ok(if refused {
        let code = describe_exit(run.exit);
        Outcome::warn(format!("stops working without {what}, with a message ({code})"), vec![finding])
    } else if only_output || compare(&judgement) == Verdict::Warn {
        Outcome::warn(format!("output differs without {what}"), vec![finding])
    } else {
        Outcome::fail(format!("stops working without {what}"), vec![finding])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_home_variables() {
        for name in ["HOME", "USERPROFILE", "XDG_CONFIG_HOME"] {
            assert!(is_home(OsStr::new(name)), "{name}");
        }
        assert!(!is_home(OsStr::new("PATH")));
        assert_eq!(is_home(OsStr::new("Home")), cfg!(windows));
    }
}
