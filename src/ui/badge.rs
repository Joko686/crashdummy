//! A flat badge in the usual size for a README.

use super::marker::{marker, stars};
use crate::model::Report;

pub fn render(report: &Report) -> String {
    const LABEL: usize = 84;
    let (value, title, color, width) = match &report.rating {
        Some(rating) => {
            let color = match rating.stars {
                s if s >= 4.5 => "#2e7d32",
                s if s >= 3.0 => "#8a6100",
                _ => "#b3261e",
            };
            let value = stars(LABEL as f32 + 7.0, 4.0, 12.0, 14.0, rating.stars, "#fff", "#ffffff59");
            (value, format!("crash test: {:.1} of 5 stars", rating.stars), color, 82)
        }
        None => {
            let value = format!(
                "<text x=\"{}\" y=\"14\" textLength=\"50\" lengthAdjust=\"spacingAndGlyphs\">not rated</text>",
                LABEL + 8
            );
            (value, "crash test: not rated".to_owned(), "#5c636a", 66)
        }
    };
    let total = LABEL + width;
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{total}\" height=\"20\" role=\"img\" aria-label=\"{title}\">\
         <title>{title}</title>\
         <clipPath id=\"r\"><rect width=\"{total}\" height=\"20\" rx=\"3\"/></clipPath>\
         <g clip-path=\"url(#r)\"><rect width=\"{LABEL}\" height=\"20\" fill=\"#2b2f33\"/>\
         <rect x=\"{LABEL}\" width=\"{width}\" height=\"20\" fill=\"{color}\"/></g>\
         {}<g fill=\"#fff\" font-family=\"Verdana,Geneva,DejaVu Sans,sans-serif\" font-size=\"11\">\
         <text x=\"21\" y=\"14\" textLength=\"56\" lengthAdjust=\"spacingAndGlyphs\">crash test</text>{value}</g></svg>\n",
        marker(11.0, 10.0, 5.0)
    )
}

#[cfg(test)]
mod tests {
    use crate::ui::sample;

    #[test]
    fn states_the_rating_as_text_too() {
        let mut report = sample::report();
        report.rating.as_mut().unwrap().stars = 3.5;
        assert!(super::render(&report).contains("aria-label=\"crash test: 3.5 of 5 stars\""));
        assert!(super::render(&sample::unrated()).contains(">not rated</text>"));
    }
}
