//! Questionable: replaces the blocks of the existing `data.bin` one by one, like a
//! database without a journal. In between, the file is neither old nor new.

use std::io::Write;
use std::{fs, thread, time::Duration};

fn main() -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new().write(true).open("data.bin")?;
    for _ in 0..10 {
        file.write_all(b"new block\n")?;
        thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}
