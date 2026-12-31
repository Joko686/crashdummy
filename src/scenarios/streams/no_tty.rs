use super::escapes::{excerpt, is_text, scan};
use super::{asks_for_colour, without_colour_settings};
use crate::context::Context;
use crate::error::Result;
use crate::model::{Group, Severity};
use crate::scenario::{Info, Outcome, Scenario};

/// Output into a pipe is for programs and files, not for a screen.
pub struct NoTty;

const ID: &str = "no-tty";

impl Scenario for NoTty {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "No escape codes in pipes",
            group: Group::Streams,
            severity: Severity::Minor,
            about: "Looks for colour and cursor codes in output that goes to a pipe; there should be none.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        if asks_for_colour(ctx) {
            return Ok(Outcome::skip("the command line itself sets the colour"));
        }
        let sandbox = ctx.sandbox()?;
        let mut spec = ctx.spec(&sandbox)?;
        without_colour_settings(&mut spec.env);
        let run = ctx.run(&spec)?;
        ctx.discard(&sandbox);

        let streams = [("stdout", &run.stdout), ("stderr", &run.stderr)];
        let printed: Vec<_> = streams.into_iter().filter(|(_, output)| !output.is_empty()).collect();
        let text: Vec<_> = printed.iter().filter(|(_, output)| is_text(output)).collect();
        if printed.is_empty() {
            return Ok(Outcome::skip("prints nothing in a normal run"));
        }
        if text.is_empty() {
            return Ok(Outcome::skip("prints only binary data"));
        }
        let mut details = Vec::new();
        for (name, output) in &text {
            let escapes = scan(output);
            if let Some(&first) = escapes.iter().find(|e| e.colour).or(escapes.first()) {
                details.push(format!("{name}: {} (one of {})", excerpt(output, first), escapes.len()));
            }
        }
        let names: Vec<&str> = text.iter().map(|(name, _)| *name).collect();
        let names = names.join(" and ");
        if details.is_empty() {
            return Ok(Outcome::pass(format!("works without a terminal, no escape codes in {names}")));
        }
        let summary = "prints escape codes for a terminal although the output goes to a pipe";
        Ok(Outcome::warn("prints escape codes into a pipe", vec![ctx.finding(ID, &[], summary, details)]))
    }
}
