//! The terminal report as an image, for a README or a pull request.
//!
//! Every span is placed on a character grid and stretched to its exact width, so the
//! columns line up with any monospace font. Stars and bars are shapes, not glyphs.

use std::fmt::Write as _;

use super::layout::{self, Role, Shape, Span, grade};
use super::marker::{YELLOW, marker, stars};
use super::terminal::filled;
use super::text::{escape, width};
use crate::model::Report;

const COLUMNS: usize = 100;
/// Size of a character cell at 13 pixels.
const CELL: f32 = 7.8;
const LINE: f32 = 19.0;
const MARGIN: f32 = 22.0;
const BAR: f32 = 38.0;

/// Dark in both GitHub themes, like a terminal.
const BACKGROUND: &str = "#121417";
const EDGE: &str = "#30353b";
const EMPTY: &str = "#33383f";

fn color(role: Role) -> &'static str {
    match role {
        Role::Plain => "#d5d9de",
        Role::Dim => "#8b939c",
        Role::Strong => "#ffffff",
        Role::Good => "#5fc77e",
        Role::Warn => "#e3b341",
        Role::Bad => "#ff7b72",
    }
}

pub fn render(report: &Report) -> String {
    let lines = layout::report(report, Shape { width: COLUMNS, wrap_commands: true });
    let total_width = COLUMNS as f32 * CELL + 2.0 * MARGIN;
    let total_height = BAR + 30.0 + lines.len() as f32 * LINE;
    let title = match report.rating {
        Some(rating) => format!("crashdummy report: {:.1} of 5 stars", rating.stars),
        None => "crashdummy report: not rated".to_owned(),
    };
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{total_width}\" height=\"{total_height}\" \
         viewBox=\"0 0 {total_width} {total_height}\" role=\"img\" aria-label=\"{title}\">\n<title>{title}</title>\n\
         <rect x=\".5\" y=\".5\" width=\"{}\" height=\"{}\" rx=\"8\" fill=\"{BACKGROUND}\" stroke=\"{EDGE}\"/>\n\
         <path d=\"M1 {BAR}H{}\" stroke=\"{EDGE}\"/>\n{}\n\
         <g font-family=\"ui-monospace,SFMono-Regular,Menlo,Consolas,'DejaVu Sans Mono',monospace\" \
         font-size=\"13\" xml:space=\"preserve\">\n\
         <text x=\"{}\" y=\"24\" fill=\"{}\">crashdummy <tspan fill=\"{}\">{}</tspan></text>\n",
        total_width - 1.0,
        total_height - 1.0,
        total_width - 1.0,
        marker(MARGIN + 7.0, BAR / 2.0, 7.0),
        MARGIN + 24.0,
        color(Role::Strong),
        color(Role::Dim),
        escape(report.version),
    );
    for (row, line) in lines.iter().enumerate() {
        let baseline = BAR + 28.0 + row as f32 * LINE;
        let mut column = 0;
        for span in line {
            column += draw(&mut out, span, MARGIN + column as f32 * CELL, baseline);
        }
        out.push('\n');
    }
    out.push_str("</g>\n</svg>\n");
    out
}

/// Draws one span and returns how many columns it took.
fn draw(out: &mut String, span: &Span, x: f32, baseline: f32) -> usize {
    match span {
        Span::Text(role, text) => {
            let columns = width(text);
            let visible = text.trim_end();
            let lead = visible.len() - visible.trim_start().len();
            let visible = visible.trim_start();
            if !visible.is_empty() {
                let weight = if *role == Role::Strong { " font-weight=\"600\"" } else { "" };
                let _ = write!(
                    out,
                    "<text x=\"{:.1}\" y=\"{baseline}\" fill=\"{}\"{weight} textLength=\"{:.1}\" \
                     lengthAdjust=\"spacingAndGlyphs\">{}</text>",
                    x + lead as f32 * CELL,
                    color(*role),
                    width(visible) as f32 * CELL,
                    escape(visible)
                );
            }
            columns
        }
        Span::Stars(value) => {
            out.push_str(&stars(x, baseline - 12.0, 14.0, 2.0 * CELL, *value, YELLOW, EMPTY));
            9
        }
        Span::Bar(score, columns) => {
            let full = *columns as f32 * CELL;
            let part = full * filled(*score, *columns) as f32 / *columns as f32;
            let top = baseline - 8.5;
            let _ = write!(
                out,
                "<rect x=\"{x}\" y=\"{top}\" width=\"{full:.1}\" height=\"8\" rx=\"1\" fill=\"{EMPTY}\"/>\
                 <rect x=\"{x}\" y=\"{top}\" width=\"{part:.1}\" height=\"8\" rx=\"1\" fill=\"{}\"/>",
                color(grade(*score))
            );
            *columns
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::sample;

    #[test]
    fn hostile_text_stays_text() {
        let svg = super::render(&sample::report());
        assert!(!svg.contains("<script"));
        assert!(svg.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(svg.contains("a &amp; b"));
        assert!(!svg.contains('\u{1b}'));
        assert!(super::render(&sample::unrated()).contains("not rated"));
    }
}
