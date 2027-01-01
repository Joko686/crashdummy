//! Command line of crashdummy itself.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{ArgGroup, Parser, ValueEnum};

use crate::app::options::AppOptions;
use crate::app::ready::Ready;
use crate::error::{Error, Result};
use crate::options::{KillAt, Options};
use crate::scenario::Info;
use crate::ui::terminal::Color;

/// Exit codes, also listed in `--help` and the README.
pub mod exit {
    pub const OK: u8 = 0;
    pub const FINDINGS: u8 = 1;
    pub const USAGE: u8 = 2;
    pub const NOT_RATED: u8 = 3;
    pub const INTERRUPTED: u8 = 130;
}

const WARNING: &str = "\
Your command really runs, often about 100 times, and gets killed on purpose. It runs
in temporary copies of the current directory, but everything else is real: network,
databases, your home directory. Do not use it on deploy scripts or on anything
else with effects outside its directory.";

const AFTER: &str = "\
Exit codes:
  0    rated, no failed check (with --min-stars: enough stars)
  1    at least one failed check (with --min-stars: too few stars)
  2    wrong usage, or crashdummy itself could not run
  3    not rated: the command fails, hangs or is not deterministic in normal runs,
       or no check could be decided
  130  interrupted

Examples:
  crashdummy -- ./build.sh
  crashdummy --exclude target -- cargo metadata --offline
  crashdummy --badge crash-test.svg --html report.html -- ./build.sh
  crashdummy --verify \"python check.py\" --min-stars 4 -- python convert.py in.csv
  crashdummy --ready port:8000 -- python -m http.server 8000";

#[derive(Debug, Parser)]
#[command(
    name = "crashdummy",
    version,
    about = "A crash test for any command-line program: up to five stars, with reasons.",
    long_about = format!("A crash test for any command-line program: up to five stars, with reasons.\n\n{WARNING}"),
    after_help = "Your command really runs, many times. See --help before testing anything with outside effects.",
    after_long_help = AFTER,
    group = ArgGroup::new("apps").args(["app", "ready"]).multiple(true),
)]
pub struct Cli {
    /// The command to test, after `--`
    #[arg(last = true, required_unless_present = "list", value_name = "COMMAND")]
    pub command: Vec<OsString>,

    /// List all checks and exit
    #[arg(long)]
    pub list: bool,

    /// Run only these checks (comma-separated ids)
    #[arg(long, value_name = "IDS", value_delimiter = ',')]
    pub only: Vec<String>,

    /// Leave out these checks (comma-separated ids)
    #[arg(long, value_name = "IDS", value_delimiter = ',')]
    pub skip: Vec<String>,

    /// Shell command that decides whether the result is correct (exit code 0)
    ///
    /// Runs in the sandbox after each tested run. Files that differ between normal runs
    /// are then left to this command instead of making the test impossible.
    #[arg(long, value_name = "COMMAND")]
    pub verify: Option<String>,

    /// Directory to copy and run in [default: current directory]
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,

    /// Do not copy matching files (repeatable), e.g. node_modules
    #[arg(long, value_name = "GLOB")]
    pub exclude: Vec<String>,

    /// Do not compare matching files (repeatable), e.g. '*.log'
    #[arg(long, value_name = "GLOB")]
    pub ignore: Vec<String>,

    /// File to feed to the command as standard input [default: nothing]
    #[arg(long, value_name = "FILE", conflicts_with = "apps")]
    pub stdin: Option<PathBuf>,

    /// Exit code of a normal run
    #[arg(
        long,
        value_name = "CODE",
        default_value_t = 0,
        conflicts_with = "apps",
        allow_negative_numbers = true
    )]
    pub expect_exit: i32,

    /// The command is an app that keeps running, such as a desktop app or a server
    ///
    /// Starts it, waits until it is ready, and asks it to stop, with settings of its own.
    /// The system keeps it from changing anything outside its test directory.
    #[arg(long)]
    pub app: bool,

    /// How an app shows that it is ready; implies --app
    ///
    /// port:8080 (accepts connections), window or window:<part of the title> (Windows only,
    /// and the default there), file:<path> (written; ~/ is the home directory of the test),
    /// or text:<words> (printed).
    #[arg(long, value_name = "SIGN")]
    pub ready: Option<Ready>,

    /// Shell command that uses the app as soon as it is ready, e.g. to change a setting
    #[arg(long = "use", value_name = "COMMAND", requires = "apps")]
    pub exercise: Option<String>,

    /// Give the app a copy of these settings of yours (repeatable), a file or directory
    ///
    /// The copy is at the same place in the home directory of the test. The original is not
    /// changed, which is checked at the end.
    #[arg(long, value_name = "PATH", requires = "apps")]
    pub data: Vec<PathBuf>,

    /// How long an app may take to end after it was asked to, in seconds
    #[arg(long, value_name = "SECONDS", default_value_t = 10, requires = "apps", value_parser = clap::value_parser!(u64).range(1..=3600))]
    pub stop_timeout: u64,

    /// Longest time for a single run, or for an app to get ready, in seconds
    #[arg(long, value_name = "SECONDS", default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..=86_400))]
    pub timeout: u64,

    /// How many moments to kill the command at
    ///
    /// On top come up to three times as many that react to file changes.
    #[arg(long, value_name = "N", default_value_t = 8, value_parser = clap::value_parser!(u32).range(1..=1000))]
    pub kills: u32,

    /// Kill at these moments instead of evenly spread ones, in milliseconds (comma-separated)
    ///
    /// The kills that react to file changes still happen. For apps, start+300 counts from
    /// the start; first+ (very first start), use+ and stop+ count from other moments.
    #[arg(long, value_name = "MS", value_delimiter = ',')]
    pub kill_at: Vec<KillAt>,

    /// Exit with 1 only below this many stars
    #[arg(long, value_name = "STARS", value_parser = stars)]
    pub min_stars: Option<f32>,

    /// Print the report as JSON
    #[arg(long)]
    pub json: bool,

    /// Also write the report as a self-contained web page
    #[arg(long, value_name = "FILE")]
    pub html: Option<PathBuf>,

    /// Also write the report as an image of the terminal output
    #[arg(long, value_name = "FILE")]
    pub svg: Option<PathBuf>,

    /// Also write a badge with the stars, for a README
    #[arg(long, value_name = "FILE")]
    pub badge: Option<PathBuf>,

    /// Write a folder for every warning and failure, to pass on to someone else
    ///
    /// With the output, the affected files and a command that shows it again, and a
    /// copy of the directory. The directories, user name and computer name are
    /// replaced; passwords and other private data in your files are not.
    #[arg(long, value_name = "DIR")]
    pub bundle: Option<PathBuf>,

    /// Report the progress on stderr for another program, one JSON object per line
    ///
    /// The test also stops when that program ends.
    #[arg(long, value_enum, value_name = "FORMAT")]
    pub progress: Option<ProgressFormat>,

    /// When to use colour
    #[arg(long, value_enum, value_name = "WHEN", default_value_t)]
    pub color: Color,

    /// Draw stars and bars with ASCII characters
    #[arg(long)]
    pub ascii: bool,

    /// Keep the temporary directories and print where they are
    #[arg(long)]
    pub keep: bool,

    /// Accept arguments that point to the original directory
    #[arg(long)]
    pub allow_outside: bool,

    /// Largest directory to copy, in megabytes
    #[arg(long, value_name = "MB", default_value_t = 500, value_parser = clap::value_parser!(u64).range(1..=1_000_000))]
    pub max_copy_mb: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ProgressFormat {
    Json,
}

fn stars(text: &str) -> std::result::Result<f32, String> {
    match text.parse::<f32>() {
        Ok(value) if (0.0..=5.0).contains(&value) => Ok(value),
        _ => Err("expected a number from 0 to 5".to_owned()),
    }
}

impl Cli {
    /// `Err` if something is missing that only matters on this system.
    pub fn options(&self) -> Result<Options> {
        let mut options = Options::new(self.command.clone());
        options.dir = self.dir.clone();
        options.only = self.only.clone();
        options.skip = self.skip.clone();
        options.verify = self.verify.clone();
        options.ignore = self.ignore.clone();
        options.exclude = self.exclude.clone();
        // The command runs elsewhere, so a relative path has to be resolved here.
        options.stdin = self.stdin.as_ref().map(|p| std::path::absolute(p).unwrap_or_else(|_| p.clone()));
        options.expect_exit = self.expect_exit;
        options.timeout = Duration::from_secs(self.timeout);
        options.kills = self.kills;
        options.kill_at = self.kill_at.clone();
        options.keep = self.keep;
        options.bundle = self.bundle.clone();
        options.allow_outside = self.allow_outside;
        options.limits.bytes = self.max_copy_mb * 1_000_000;
        if self.app || self.ready.is_some() {
            let ready = match &self.ready {
                Some(ready) => ready.clone(),
                None if cfg!(windows) => Ready::Window(None),
                None => {
                    return Err(Error::msg(
                        "say how the app shows that it is ready, e.g. --ready port:8080 or --ready text:listening",
                    ));
                }
            };
            options.app = Some(AppOptions {
                ready,
                exercise: self.exercise.clone(),
                data: self.data.iter().map(|path| at_home(path)).collect(),
                stop_timeout: Duration::from_secs(self.stop_timeout),
            });
        }
        if options.app.is_none()
            && let Some(kill) = options.kill_at.iter().find(|kill| kill.phase.is_some())
        {
            return Err(Error::msg(format!("--kill-at {kill} is only for apps, with --app or --ready")));
        }
        Ok(options)
    }
}

/// `~/x` as it is meant, since not every shell replaces it for programs.
fn at_home(path: &Path) -> PathBuf {
    match (path.strip_prefix("~"), std::env::home_dir()) {
        (Ok(inside), Some(home)) => home.join(inside),
        _ => path.to_owned(),
    }
}

/// What `--list` shows.
pub fn all_checks() -> Vec<Info> {
    let commands = crate::scenarios::all().into_iter().map(|scenario| scenario.info());
    commands.chain(crate::app::checks::ALL.iter().map(|check| check.info())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn options_of_the_command_are_not_ours() {
        let cli = Cli::try_parse_from(["crashdummy", "--json", "--", "tool", "--json", "--help"]).unwrap();
        assert_eq!(cli.command, ["tool", "--json", "--help"]);
    }

    #[test]
    fn a_command_is_required_unless_listing() {
        assert!(Cli::try_parse_from(["crashdummy"]).is_err());
        assert!(Cli::try_parse_from(["crashdummy", "--list"]).is_ok());
        assert!(Cli::try_parse_from(["crashdummy", "--min-stars", "6", "--", "x"]).is_err());
        assert!(Cli::try_parse_from(["crashdummy", "--min-stars", "NaN", "--", "x"]).is_err());
    }

    #[test]
    fn options_for_apps_need_an_app() {
        let parse = |options: &[&str]| {
            Cli::try_parse_from([&["crashdummy"], options, &["--", "x"]].concat())
                .map(|cli| cli.options().map(|options| options.app))
        };
        assert!(parse(&["--use", "x"]).is_err());
        assert!(parse(&["--stop-timeout", "3"]).is_err());
        assert!(parse(&["--app", "--stdin", "x"]).is_err());
        assert!(parse(&["--ready", "port:1", "--expect-exit", "1"]).is_err());
        assert_eq!(parse(&[]).unwrap().unwrap().map(|app| app.ready), None);
        let app = parse(&["--ready", "port:1", "--use", "x"]).unwrap().unwrap().unwrap();
        assert_eq!((app.ready, app.exercise.as_deref()), (Ready::Port(1), Some("x")));
        // Elsewhere nothing could be assumed.
        assert_eq!(parse(&["--app"]).unwrap().is_ok(), cfg!(windows));
    }
}
