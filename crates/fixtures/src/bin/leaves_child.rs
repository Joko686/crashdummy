//! Starts a copy of itself that keeps writing `tick.txt`, and exits without waiting.
//! crashdummy has to end that child together with the parent.

use std::process::{Command, Stdio};
use std::{fs, thread, time::Duration};

#[allow(clippy::zombie_processes)] // Leaving the child behind is the point.
fn main() {
    if let Some(target) = std::env::args().nth(1) {
        for tick in 0..2000 {
            let _ = fs::write(&target, tick.to_string());
            thread::sleep(Duration::from_millis(5));
        }
        return;
    }
    let target = std::env::current_dir().unwrap().join("tick.txt");
    Command::new(std::env::current_exe().unwrap()).arg(&target).stdin(Stdio::null()).spawn().unwrap();
    while !target.exists() {
        thread::sleep(Duration::from_millis(1));
    }
}
