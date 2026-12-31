//! Defect: converts `in.txt` to upper case in place. A kill destroys the only copy, and
//! the next run then works on what is left.

use std::io::Write;
use std::{fs, thread, time::Duration};

fn main() -> std::io::Result<()> {
    let input = fs::read_to_string("in.txt")?;
    let mut file = fs::File::create("in.txt")?;
    for line in input.lines() {
        writeln!(file, "{}", line.to_uppercase())?;
        thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}
