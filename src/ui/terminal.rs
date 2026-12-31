//! Prints lines to a terminal or a pipe, and finds out what the other end can show.

use std::io::{self, IsTerminal};

use super::layout::{Line, Role, Shape, Span, grade};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, clap::ValueEnum)]
pub enum Color {
    /// On a terminal, unless NO_COLOR is set
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub color: bool,
    /// Stars and bars as symbols instead of ASCII.
    pub symbols: bool,
}

/// Widest report; longer lines are hard to read.
const WIDEST: usize = 100;
/// Without a terminal there is no width to ask for; logs and files have room.
const PIPED: usize = 100;

impl Style {
    /// What fits stdout.
    pub fn detect(color: Color, ascii: bool) -> Self {
        let terminal = io::stdout().is_terminal();
        let color = match color {
            Color::Always => true,
            Color::Never => false,
            Color::Auto => {
                let set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
                let forced = std::env::var("CLICOLOR_FORCE").is_ok_and(|v| !v.is_empty() && v != "0");
                let dumb = std::env::var("TERM").is_ok_and(|term| term == "dumb");
                !set("NO_COLOR") && (forced || (terminal && !dumb))
            }
        };
        // An old Windows console that refuses escape sequences would print them.
        let color = color && (!terminal || platform::enable_escapes(&io::stdout()));
        Style { color, symbols: !ascii && platform::shows_symbols(terminal) }
    }
}

/// The width to lay out for. Commands stay whole, so that they can be copied.
pub fn shape() -> Shape {
    let width =
        if io::stdout().is_terminal() { platform::width().unwrap_or(PIPED).clamp(40, WIDEST) } else { PIPED };
    Shape { width, wrap_commands: false }
}

pub fn render(lines: &[Line], style: Style) -> String {
    let mut out = String::new();
    for line in lines {
        for span in line {
            match span {
                Span::Text(role, text) => paint(&mut out, code(*role), text, style),
                Span::Stars(stars) => {
                    paint(&mut out, "33", &stars_text(*stars, style.symbols), style);
                }
                Span::Bar(score, columns) => {
                    let filled = filled(*score, *columns);
                    let (full, empty) = if style.symbols { ("█", "░") } else { ("#", "-") };
                    paint(&mut out, code(grade(*score)), &full.repeat(filled), style);
                    paint(&mut out, "2", &empty.repeat(columns - filled), style);
                }
            }
        }
        out.truncate(out.trim_end_matches(' ').len());
        out.push('\n');
    }
    out
}

/// Never full unless everything passed, never empty unless nothing did.
pub fn filled(score: f32, columns: usize) -> usize {
    let exact = score * columns as f32;
    let rounded = exact.round() as usize;
    if score >= 1.0 {
        columns
    } else if score <= 0.0 {
        0
    } else {
        rounded.clamp(1, columns.saturating_sub(1).max(1))
    }
}

/// Nine columns: `★ ★ ★ ½ ☆`, or `* * * + .` in ASCII.
fn stars_text(stars: f32, symbols: bool) -> String {
    let [full, half, empty] = if symbols { ["★", "½", "☆"] } else { ["*", "+", "."] };
    let one = |index: usize| match stars - index as f32 {
        left if left >= 1.0 => full,
        left if left >= 0.5 => half,
        _ => empty,
    };
    (0..5).map(one).collect::<Vec<_>>().join(" ")
}

fn code(role: Role) -> &'static str {
    match role {
        Role::Plain => "",
        Role::Dim => "2",
        Role::Strong => "1",
        Role::Good => "32",
        Role::Warn => "33",
        Role::Bad => "1;31",
    }
}

fn paint(out: &mut String, code: &str, text: &str, style: Style) {
    if !style.color || code.is_empty() || text.trim().is_empty() {
        out.push_str(text);
    } else {
        out.push_str(&format!("\u{1b}[{code}m{text}\u{1b}[0m"));
    }
}

#[cfg(unix)]
pub(super) mod platform {
    use std::os::fd::AsRawFd;

    pub fn width() -> Option<usize> {
        // SAFETY: all zeroes is valid for this C struct, and it outlives the call.
        let size = unsafe {
            let mut size: libc::winsize = std::mem::zeroed();
            let result = libc::ioctl(std::io::stdout().as_raw_fd(), libc::TIOCGWINSZ, &mut size);
            (result == 0).then_some(size)?
        };
        (size.ws_col > 0).then_some(size.ws_col as usize)
    }

    pub fn enable_escapes<T>(_stream: &T) -> bool {
        true
    }

    /// The first of these variables that is set decides, as in the C library.
    pub fn shows_symbols(_terminal: bool) -> bool {
        ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .filter_map(|name| std::env::var(name).ok())
            .find(|value| !value.is_empty())
            .is_some_and(|value| value.to_lowercase().replace('-', "").contains("utf8"))
    }
}

#[cfg(windows)]
pub(super) mod platform {
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::System::Console::{
        CONSOLE_SCREEN_BUFFER_INFO, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode,
        GetConsoleScreenBufferInfo, SetConsoleMode,
    };

    pub fn width() -> Option<usize> {
        // SAFETY: all zeroes is valid for this C struct, and it outlives the call.
        let info = unsafe {
            let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
            let result = GetConsoleScreenBufferInfo(std::io::stdout().as_raw_handle(), &mut info);
            (result != 0).then_some(info)?
        };
        usize::try_from(info.srWindow.Right - info.srWindow.Left + 1).ok()
    }

    /// Asks the console to interpret escape sequences. False if it cannot.
    pub fn enable_escapes<T: AsRawHandle>(stream: &T) -> bool {
        let mut mode = 0;
        // SAFETY: the handle belongs to an open standard stream; `mode` outlives the call.
        unsafe {
            GetConsoleMode(stream.as_raw_handle(), &mut mode) != 0
                && SetConsoleMode(stream.as_raw_handle(), mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
        }
    }

    /// The old console window often has a font without stars. Newer terminals announce
    /// themselves; a pipe or file gets UTF-8.
    pub fn shows_symbols(terminal: bool) -> bool {
        !terminal
            || ["WT_SESSION", "TERM_PROGRAM", "TERM"].iter().any(|name| std::env::var_os(name).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{layout, sample};

    const PLAIN: Style = Style { color: false, symbols: true };

    #[test]
    fn stars_show_half_steps() {
        assert_eq!(stars_text(3.5, true), "★ ★ ★ ½ ☆");
        assert_eq!(stars_text(0.0, false), ". . . . .");
        assert_eq!(stars_text(5.0, false), "* * * * *");
    }

    #[test]
    fn a_bar_is_full_or_empty_only_at_the_ends() {
        assert_eq!(filled(1.0, 24), 24);
        assert_eq!(filled(0.0, 24), 0);
        assert_eq!(filled(0.99, 24), 23);
        assert_eq!(filled(0.01, 24), 1);
    }

    #[test]
    fn without_colour_there_are_no_escapes_and_no_trailing_spaces() {
        let lines = layout::report(&sample::report(), Shape { width: 80, wrap_commands: false });
        let out = render(&lines, PLAIN);
        assert!(!out.contains('\u{1b}'));
        assert!(out.lines().all(|line| !line.ends_with(' ')), "{out}");
        let ascii = render(&lines, Style { color: false, symbols: false });
        assert!(ascii.is_ascii(), "{ascii}");
    }

    #[test]
    fn colour_is_always_switched_off_again() {
        let lines = layout::report(&sample::report(), Shape { width: 80, wrap_commands: false });
        let out = render(&lines, Style { color: true, symbols: true });
        assert!(out.lines().all(|line| !line.contains('\u{1b}')
            || line.trim_end().ends_with("\u{1b}[0m")
            || line.rfind("\u{1b}[0m") == line.rfind('\u{1b}')));
        assert!(out.contains("\u{1b}[1;31mFAIL\u{1b}[0m"));
    }
}
