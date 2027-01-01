use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use crashdummy::app::{self, checks};
use crashdummy::cli::{self, Cli, ProgressFormat, exit};
use crashdummy::engine::{self, Observer, Silent};
use crashdummy::model::{Report, Verdict};
use crashdummy::ui::events::Events;
use crashdummy::ui::files::Target;
use crashdummy::ui::progress::Progress;
use crashdummy::ui::terminal::{self, Style};
use crashdummy::ui::{badge, html, layout, svg};
use crashdummy::{Error, bundle, interrupt, scenarios};

type Render = fn(&Report) -> String;

fn main() -> ExitCode {
    #[cfg(windows)]
    if let Some(code) = app::process::ctrl_c::as_helper() {
        return code;
    }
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
    let style = Style::detect(cli.color, cli.ascii);
    if cli.list {
        print(&terminal::render(&layout::list(&cli::all_checks(), terminal::shape()), style))?;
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

    let report = test(cli)?;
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

fn test(cli: &Cli) -> crashdummy::Result<Report> {
    let options = cli.options()?;
    let run = |observer: &dyn Observer| match &options.app {
        Some(app) => app::run(&options, app, checks::ALL, observer),
        None => engine::run(&options, &scenarios::all(), observer),
    };
    if cli.progress == Some(ProgressFormat::Json) {
        interrupt::watch_parent();
        return run(&Events::default());
    }
    if !io::stderr().is_terminal() {
        return run(&Silent);
    }
    let warning = match &options.app {
        Some(_) => {
            "Your app now starts many times, with settings of its own, and gets killed on purpose.\n\
             It cannot change files anywhere else, but what it does over the network is real.\n\
             Ctrl-C stops the test.\n"
        }
        None => {
            "Your command now runs many times in temporary copies of this directory and gets killed on purpose.\n\
             Anything it does outside that directory is real. Ctrl-C stops the test.\n"
        }
    };
    let _ = writeln!(io::stderr(), "{warning}");
    run(&Progress::start())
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
