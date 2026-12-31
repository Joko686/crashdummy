//! Defect: every run adds another line, so running twice changes the result.

use std::io::Write;

fn main() {
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open("log.txt").unwrap();
    writeln!(file, "ran").unwrap();
}
