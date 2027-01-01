use super::Check;
use crate::app::Normal;
use crate::app::bench::Bench;
use crate::app::process::Asked;
use crate::app::session::{End, Stop};
use crate::context::human;
use crate::crash::printable;
use crate::error::Result;
use crate::model::{Group, Severity};
use crate::scenario::{Info, Outcome};

/// Looks at how the normal runs ended.
pub struct Stops;

const ID: &str = "app-stop";

impl Check for Stops {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "Stops when asked",
            group: Group::App,
            severity: Severity::Major,
            about: "Closes the window or sends Ctrl-C; the app should end in time, with everything it started.",
        }
    }

    fn run(&self, bench: &Bench, normal: &Normal) -> Result<Outcome> {
        let stops = &normal.stops;
        if stops.iter().any(|stop| stop.asked == Asked::Impossible) {
            return Ok(Outcome::skip("it has neither a window nor a console, so nobody can ask it to stop"));
        }
        let Some((bad, what)) = stops.iter().find_map(|stop| Some((stop, problem(stop)?))) else {
            let longest = stops.iter().map(|stop| stop.took).max().unwrap_or_default();
            let asked = stops.first().map_or("", |stop| stop.asked.how());
            return Ok(Outcome::pass(format!(
                "ended every time after {asked}, within {}, and left nothing running",
                human(longest)
            )));
        };
        let mut details: Vec<String> = bad
            .windows
            .iter()
            .map(|title| format!("still open: window \"{}\"", printable(title, 80)))
            .collect();
        let count = stops.iter().filter(|stop| problem(stop).is_some()).count();
        details.push(format!("seen in {count} of {} normal runs", stops.len()));
        let background =
            bad.asked == Asked::Window && bad.windows.is_empty() && matches!(bad.end, End::Deaf(_));
        if background {
            details.push("its window is gone, so it may go on in the background on purpose".to_owned());
        }
        let finding = bench.options.finding(ID, &[], format!("after {}: {what}", bad.asked.how()), details);
        Ok(if background { Outcome::warn(what, vec![finding]) } else { Outcome::fail(what, vec![finding]) })
    }
}

fn problem(stop: &Stop) -> Option<String> {
    match &stop.end {
        End::Clean => None,
        End::Crashed(sign) => {
            Some(format!("it {}", sign.replacen("unhandled error", "ended with an unhandled error", 1)))
        }
        End::Left(names) => Some(format!("it ended, but left {} running", list(names))),
        End::Deaf(names) => Some(format!("{} still running after {}", list(names), human(stop.took))),
    }
}

/// `a.exe, b.exe (3 times)`
fn list(names: &[String]) -> String {
    let mut distinct: Vec<(&str, usize)> = Vec::new();
    for name in names {
        match distinct.iter_mut().find(|(known, _)| known == name) {
            Some((_, count)) => *count += 1,
            None => distinct.push((name, 1)),
        }
    }
    let shown = distinct.iter().map(|(name, count)| match count {
        1 => printable(name, 40),
        n => format!("{} ({n} times)", printable(name, 40)),
    });
    shown.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_with_the_same_name_are_counted() {
        assert_eq!(list(&["a".into(), "b".into(), "a".into()]), "a (2 times), b");
    }
}
