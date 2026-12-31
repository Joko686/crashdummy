use super::escapes::{excerpt, has_colour, is_text, scan};
use super::{asks_for_colour, without_colour_settings};
use crate::context::Context;
use crate::error::Result;
use crate::model::{Group, Severity};
use crate::runner::{Exit, Finished};
use crate::scenario::{Info, Outcome, Scenario};

/// `NO_COLOR`, see <https://no-color.org>.
pub struct NoColor;

const ID: &str = "no-color";

#[derive(Clone, Copy)]
enum Place {
    Pipe,
    Terminal,
}

impl Scenario for NoColor {
    fn info(&self) -> Info {
        Info {
            id: ID,
            title: "NO_COLOR is respected",
            group: Group::Streams,
            severity: Severity::Minor,
            about: "Sets NO_COLOR where the command prints in colour, if needed on a terminal; the colour should go.",
        }
    }

    fn run(&self, ctx: &Context) -> Result<Outcome> {
        if asks_for_colour(ctx) {
            return Ok(Outcome::skip("the command line itself sets the colour"));
        }
        // Most programs use colour only on a terminal, but a pipe is easier to observe.
        for (place, name) in [(Place::Pipe, "in a pipe"), (Place::Terminal, "on a terminal")] {
            let normal = start(ctx, place, false)?;
            if coloured(&normal).is_none() {
                if matches!(place, Place::Terminal) && normal.exit == Exit::TimedOut {
                    return Ok(Outcome::skip(
                        "does not finish on a terminal and showed no colour until then",
                    ));
                }
                continue;
            }
            let quiet = start(ctx, place, true)?;
            if let Some(output) = coloured(&quiet) {
                let first = scan(output).into_iter().find(|escape| escape.colour);
                let details = first.map(|escape| format!("printed: {}", excerpt(output, escape)));
                let summary = format!("still prints colour {name} with NO_COLOR=1");
                let finding = ctx.finding(ID, &[], summary, details.into_iter().collect());
                return Ok(Outcome::fail("prints colour although NO_COLOR is set", vec![finding]));
            }
            return Ok(if quiet.exit == Exit::TimedOut {
                Outcome::skip(format!("does not finish {name} with NO_COLOR, so colour may still follow"))
            } else {
                Outcome::pass(format!("prints colour {name}, but not with NO_COLOR"))
            });
        }
        Ok(Outcome::skip("never uses colour, neither in a pipe nor on a terminal"))
    }
}

fn start(ctx: &Context, place: Place, no_color: bool) -> Result<Finished> {
    let sandbox = ctx.sandbox()?;
    let mut spec = ctx.spec(&sandbox)?;
    without_colour_settings(&mut spec.env);
    if no_color {
        spec.env.set("NO_COLOR", "1");
    }
    let run = match place {
        Place::Pipe => ctx.run(&spec)?,
        Place::Terminal => {
            spec.env.set("TERM", "xterm-256color");
            // A pager would wait for keys.
            spec.env.set("PAGER", "cat");
            spec.env.set("GIT_PAGER", "cat");
            ctx.run_in_terminal(&spec)?
        }
    };
    ctx.discard(&sandbox);
    Ok(run)
}

/// The output stream that contains colour.
fn coloured(run: &Finished) -> Option<&[u8]> {
    [&run.stdout, &run.stderr].into_iter().map(Vec::as_slice).find(|out| is_text(out) && has_colour(out))
}
