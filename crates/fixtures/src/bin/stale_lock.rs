//! Defect: guards itself with a lock file that a kill leaves behind, and the next run
//! refuses to start. What it does when the lock exists depends on the argument: `refuse`
//! (default) ends with a message, `silent` without one, `panic` crashes, `wait` waits
//! for as long as it takes.

use std::{fs, process, thread, time::Duration};

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    while let Err(error) = fs::OpenOptions::new().write(true).create_new(true).open("app.lock") {
        match mode.as_str() {
            "panic" => panic!("cannot create app.lock: {error}"),
            "wait" => thread::sleep(Duration::from_millis(5)),
            "silent" => process::exit(1),
            _ => {
                eprintln!("another instance is running (app.lock exists)");
                process::exit(1);
            }
        }
    }
    thread::sleep(Duration::from_millis(200));
    let temporary = std::env::temp_dir().join("stale-lock.tmp");
    fs::write(&temporary, "result\n").unwrap();
    fs::rename(&temporary, "out.txt").unwrap();
    // On Windows a waiting instance may hold the file open for a moment.
    while fs::remove_file("app.lock").is_err() {
        thread::sleep(Duration::from_millis(1));
    }
}
