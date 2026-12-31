//! Defect: announces itself and then gives way to any other instance. Two instances
//! started together both give up.

use std::{fs, process, thread, time::Duration};

fn main() -> std::io::Result<()> {
    let marker = format!("running-{}", process::id());
    fs::write(&marker, "")?;
    thread::sleep(Duration::from_millis(100));
    let running = fs::read_dir(".")?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("running-"))
        .count();
    // Stay visible until the other one has looked as well.
    thread::sleep(Duration::from_millis(150));
    fs::remove_file(&marker)?;
    if running > 1 {
        eprintln!("another instance is running");
        process::exit(1);
    }
    fs::write("out.txt", "result\n")
}
