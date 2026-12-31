//! Defect: writes `out.txt` slowly and in place, so a kill leaves half a file. The next
//! run starts over and repairs it.

use std::io::Write;
use std::{fs, thread, time::Duration};

fn main() -> std::io::Result<()> {
    let mut file = fs::File::create("out.txt")?;
    for number in 0..20 {
        writeln!(file, "row {number}")?;
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
