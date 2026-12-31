//! Defect: cannot cope with a time zone ahead of UTC.

fn main() {
    let zone = std::env::var("TZ").unwrap_or_default();
    assert!(!zone.contains("-14") && !zone.contains("Kiritimati"), "negative offset");
    std::fs::write("out.txt", "done\n").unwrap();
}
