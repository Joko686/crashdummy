//! Known good: holds a lock of the operating system, which disappears with the process,
//! and a second instance refuses with a message.

use std::{fs, process, thread, time::Duration};

fn main() -> std::io::Result<()> {
    let lock = fs::File::create("app.lock")?;
    if lock.try_lock().is_err() {
        eprintln!("another instance is running");
        process::exit(1);
    }
    let temporary = std::env::temp_dir().join("polite-lock.tmp");
    fs::write(&temporary, "result\n")?;
    thread::sleep(Duration::from_millis(80));
    fs::rename(&temporary, "out.txt")
}
