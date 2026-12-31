//! Writes `out.txt` and prints 200 kB, more than fits into a pipe. The first argument
//! says what happens when nobody reads that: `quiet` (known good) ends with code 1,
//! `panic` crashes like every plain `println!`, `retry` tries again forever, `lie` ends
//! early with code 0 and without having written the file.

use std::io::Write;
use std::time::Duration;

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let finish = || std::fs::write("out.txt", "result\n").unwrap();
    if mode != "lie" {
        finish();
    }
    let mut out = std::io::stdout();
    for number in 0..2000 {
        let line = format!("{number:0>99}");
        match mode.as_str() {
            "panic" => println!("{line}"),
            "retry" => {
                while writeln!(out, "{line}").is_err() {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            "lie" if writeln!(out, "{line}").is_err() => return,
            "lie" => {}
            _ if writeln!(out, "{line}").is_err() => std::process::exit(1),
            _ => {}
        }
    }
    if mode == "lie" {
        finish();
    }
}
