use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use crashdummy::cli::{Cli, ProgressFormat, exit};
use crashdummy::engine::{self, Silent};
use crashdummy::model::{Report, Verdict};
use crashdummy::scenario::Scenario;
use crashdummy::ui::events::Events;
use crashdummy::ui::files::Target;
use crashdummy::ui::progress::Progress;
use crashdummy::ui::terminal::{self, Style};
use crashdummy::ui::{badge, html, layout, svg};
use crashdummy::{Error, bundle, interrupt, scenarios};

type Render = fn(&Report) -> String;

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
    let style = Style::detect(cli.color, cli.ascii);
    if cli.list {
        print(&terminal::render(&layout::list(&scenarios, terminal::shape()), style))?;
        return Ok(exit::OK);
    }
    // Before the long run, so that a wrong path is not noticed only at its end.
    let mut files: Vec<(Target, Render)> = Vec::new();
    for (path, render) in
        [(&cli.html, html::render as Render), (&cli.svg, svg::render), (&cli.badge, badge::render)]
    {
        if let Some(path) = path {
            files.push((Target::new(path)?, render));
        }
    }
    if let Some(dir) = &cli.bundle {
        bundle::check(dir)?;
    }

    let report = test(cli, &scenarios)?;
    if let Some(dir) = &cli.bundle {
        tell_about_bundle(dir, &report);
    }
    for (target, render) in &files {
        target.write(&render(&report))?;
    }
    if cli.json {
        let json = serde_json::to_string_pretty(&report)
            .map_err(|e| Error::msg(format!("cannot write the report as JSON: {e}")))?;
        print(&(json + "\n"))?;
    } else {
        print(&terminal::render(&layout::report(&report, terminal::shape()), style))?;
    }
    Ok(exit_code(&report, cli.min_stars))
}

fn test(cli: &Cli, scenarios: &[&dyn Scenario]) -> crashdummy::Result<Report> {
    if cli.progress == Some(ProgressFormat::Json) {
        interrupt::watch_parent();
        return engine::run(&cli.options(), scenarios, &Events::default());
    }
    if !io::stderr().is_terminal() {
        return engine::run(&cli.options(), scenarios, &Silent);
    }
    let _ = writeln!(
        io::stderr(),
        "Your command now runs many times in temporary copies of this directory and gets killed on purpose.\n\
         Anything it does outside that directory is real. Ctrl-C stops the test.\n"
    );
    engine::run(&cli.options(), scenarios, &Progress::start())
}

fn tell_about_bundle(dir: &Path, report: &Report) {
    let line = if !bundle::has_findings(report) {
        "no warning or failure, so no bundle was written".to_owned()
    } else if dir.join("report.json").is_file() {
        let dir = dir.display();
        format!("bundle written to {dir}; it holds a copy of this directory, look through it before sharing")
    } else {
        return; // A note in the report says why.
    };
    let _ = writeln!(io::stderr(), "crashdummy: {line}");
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
