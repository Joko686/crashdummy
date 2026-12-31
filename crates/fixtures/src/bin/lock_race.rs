//! Defect: checks for the lock file and creates it in two steps. Two instances started
//! together both pass the check and mix their rows in `out.txt`.

use std::io::Write;
use std::path::Path;
use std::{fs, process, thread, time::Duration};

fn main() -> std::io::Result<()> {
    if Path::new("app.lock").exists() {
        eprintln!("another instance is running (app.lock exists)");
        process::exit(1);
    }
    thread::sleep(Duration::from_millis(150));
    fs::write("app.lock", "")?;
    fs::write("out.txt", "")?;
    let mut file = fs::OpenOptions::new().append(true).open("out.txt")?;
    for number in 0..20 {
        file.write_all(format!("row {number}\n").as_bytes())?;
        thread::sleep(Duration::from_millis(5));
    }
    let _ = fs::remove_file("app.lock");
    Ok(())
}
