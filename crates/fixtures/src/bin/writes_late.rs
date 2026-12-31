//! Defect: computes for a long time and then writes `out.txt` in place within a short
//! moment, which evenly spaced kills miss.

use std::io::Write;
use std::{fs, thread, time::Duration};

fn main() -> std::io::Result<()> {
    thread::sleep(Duration::from_millis(400));
    let mut file = fs::File::create("out.txt")?;
    file.write_all(b"first half, ")?;
    thread::sleep(Duration::from_millis(15));
    file.write_all(b"second half\n")
}
