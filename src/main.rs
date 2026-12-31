use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use clap::Parser;
use crashdummy::cli::{Cli, exit};
use crashdummy::engine::{self, Observer, Silent};
use crashdummy::model::{Report, Verdict};
use crashdummy::{Error, interrupt, scenarios, ui};

fn main() -> ExitCode {
    let cli = Cli::parse();
    interrupt::install();
    match run(&cli) {
        Ok(code) => ExitCode::from(code),
        Err(Error::Interrupted) => {
            let _ = writeln!(io::stderr(), "crashdummy: interrupted");
            ExitCode::from(exit::INTERRUPTED)
        }
        Err(Error::Message(text)) => {
            let _ = writeln!(io::stderr(), "crashdummy: {text}");
            ExitCode::from(exit::USAGE)
        }
    }
}

fn run(cli: &Cli) -> crashdummy::Result<u8> {
    let scenarios = scenarios::all();
    if cli.list {
        print(&ui::list(&scenarios))?;
        return Ok(exit::OK);
    }
    let progress = ui::Progress;
    let observer: &dyn Observer = if io::stderr().is_terminal() { &progress } else { &Silent };
    let report = engine::run(&cli.options(), &scenarios, observer)?;
    if cli.json {
        let json = serde_json::to_string_pretty(&report)
            .map_err(|e| Error::msg(format!("cannot write the report as JSON: {e}")))?;
        print(&(json + "\n"))?;
    } else {
        print(&ui::report(&report))?;
    }
    Ok(exit_code(&report, cli.min_stars))
}

fn exit_code(report: &Report, min_stars: Option<f32>) -> u8 {
    let Some(rating) = report.rating else {
        return exit::NOT_RATED;
    };
    let enough = match min_stars {
        Some(minimum) => rating.stars >= minimum,
        None => report.checks.iter().all(|c| c.verdict != Verdict::Fail),
    };
    if enough { exit::OK } else { exit::FINDINGS }
}

/// Like `print!`, but a reader that went away (`| head`) is not an error.
fn print(text: &str) -> crashdummy::Result<()> {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => {
            Err(Error::msg(format!("cannot write the report: {e}")))
        }
        _ => Ok(()),
    }
}
