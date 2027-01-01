//! Writes to every path given as an argument, as an app does that has the real place of its
//! settings written down somewhere. Reports what worked, then keeps running.

use std::fs;
use std::path::Path;

fn main() {
    for argument in std::env::args().skip(1) {
        let path = Path::new(&argument);
        let change = || {
            fs::OpenOptions::new().append(true).open(path)?;
            fs::write(path, "overwritten")
        };
        println!("change {}", if change().is_ok() { "worked" } else { "refused" });
        println!("delete {}", if fs::remove_file(path).is_ok() { "worked" } else { "refused" });
        println!(
            "create {}",
            if fs::write(path.with_extension("new"), "x").is_ok() { "worked" } else { "refused" }
        );
        println!("read {}", if fs::read(path).is_ok() { "worked" } else { "refused" });
    }
    println!("done");
    std::thread::sleep(std::time::Duration::from_secs(60));
}
