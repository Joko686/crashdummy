//! Defect: continues a partial `out.txt`, but repeats the last row that was already
//! there. An undisturbed second run is fine.

use std::io::Write;
use std::{fs, thread, time::Duration};

const ROWS: usize = 20;

fn main() -> std::io::Result<()> {
    let present = fs::read_to_string("out.txt").map_or(0, |text| text.lines().count());
    if present >= ROWS {
        return Ok(());
    }
    let mut file = fs::OpenOptions::new().create(true).append(true).open("out.txt")?;
    for number in present.saturating_sub(1)..ROWS {
        file.write_all(format!("row {number}\n").as_bytes())?;
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
