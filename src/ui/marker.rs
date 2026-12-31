//! The round target from crash test footage, the only decoration crashdummy uses.

pub const YELLOW: &str = "#f2c200";
pub const BLACK: &str = "#15171a";

/// SVG elements for the marker, centred at (`x`, `y`).
pub fn marker(x: f32, y: f32, radius: f32) -> String {
    let r = radius;
    format!(
        "<g transform=\"translate({x} {y})\"><circle r=\"{r}\" fill=\"{YELLOW}\"/>\
         <path d=\"M0 0V-{r}A{r} {r} 0 0 1 {r} 0ZM0 0V{r}A{r} {r} 0 0 1 -{r} 0Z\" fill=\"{BLACK}\"/>\
         <circle r=\"{r}\" fill=\"none\" stroke=\"{YELLOW}\" stroke-width=\"{:.2}\"/></g>",
        r * 0.14
    )
}

/// Path data of a five-pointed star in a square of `size` at (`x`, `y`).
pub fn star(x: f32, y: f32, size: f32) -> String {
    let (cx, cy, outer) = (x + size / 2.0, y + size * 0.53, size * 0.52);
    let points: Vec<String> = (0..10)
        .map(|index| {
            let radius = if index % 2 == 0 { outer } else { outer * 0.42 };
            let angle = (index as f32 * 36.0 - 90.0).to_radians();
            format!("{:.2} {:.2}", cx + radius * angle.cos(), cy + radius * angle.sin())
        })
        .collect();
    format!("M{}Z", points.join("L"))
}

/// Five stars in a row as SVG elements. At most one row per document,
/// because the clip path has a fixed id.
pub fn stars(x: f32, y: f32, size: f32, step: f32, filled: f32, on: &str, off: &str) -> String {
    let row: String = (0..5).map(|index| star(x + step * index as f32, y, size)).collect();
    // The clip ends inside a star only at its centre, since stars come in half steps.
    let whole = filled.floor();
    let edge = whole * step + if filled > whole { size / 2.0 } else { 0.0 };
    format!(
        "<clipPath id=\"stars\"><rect x=\"{x}\" y=\"{}\" width=\"{edge:.2}\" height=\"{}\"/></clipPath>\
         <path d=\"{row}\" fill=\"{off}\"/><path d=\"{row}\" fill=\"{on}\" clip-path=\"url(#stars)\"/>",
        y - 1.0,
        size + 2.0
    )
}
