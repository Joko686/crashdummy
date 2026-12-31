//! Pipes and terminals: what the command reads from and prints to.

mod closed_stdin;
mod closed_stdout;
mod escapes;
mod no_color;
mod no_tty;

use crate::context::Context;
use crate::runner::Env;
use crate::scenario::Scenario;

pub(super) const SCENARIOS: &[&dyn Scenario] =
    &[&closed_stdout::ClosedStdout, &closed_stdin::ClosedStdin, &no_tty::NoTty, &no_color::NoColor];

/// Settings of the user or of a CI system that switch colour on or off everywhere.
const COLOUR_SETTINGS: [&str; 6] =
    ["NO_COLOR", "CLICOLOR", "CLICOLOR_FORCE", "FORCE_COLOR", "CARGO_TERM_COLOR", "PY_COLORS"];

/// Lets the command decide about colour by itself.
fn without_colour_settings(env: &mut Env) {
    for name in COLOUR_SETTINGS {
        env.remove(name);
    }
}

/// Does the command line itself ask for colour, like `--color=always` or git's
/// `-c color.ui=always`? That rightly beats pipes and `NO_COLOR`.
fn asks_for_colour(ctx: &Context) -> bool {
    ctx.options().command_text().iter().skip(1).any(|arg| sets_colour(arg))
}

fn sets_colour(arg: &str) -> bool {
    let arg = arg.to_lowercase();
    let named = |text: &str| text.contains("color") || text.contains("colour");
    (arg.starts_with('-') && named(&arg)) || arg.split_once('=').is_some_and(|(name, _)| named(name))
}

#[cfg(test)]
mod tests {
    use super::sets_colour;

    #[test]
    fn recognises_colour_options() {
        for arg in ["--color", "--color=always", "--colour", "color.ui=always", "-fdiagnostics-color"] {
            assert!(sets_colour(arg), "{arg}");
        }
        for arg in ["colors.txt", "src/color/main.py", "-c", "name=color"] {
            assert!(!sets_colour(arg), "{arg}");
        }
    }
}
