//! Questionable: writes through a temporary file with a new name each time, next to the
//! result. A kill leaves it there forever, but the next run is fine.

use std::{fs, process, thread, time::Duration};

fn main() -> std::io::Result<()> {
    let temporary = format!("out.txt.{}.tmp", process::id());
    fs::write(&temporary, "result\n")?;
    thread::sleep(Duration::from_millis(80));
    fs::rename(&temporary, "out.txt")
}
