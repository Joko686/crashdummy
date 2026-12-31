//! Known good: derives `out.txt` from `in.txt`, slowly, through a temporary file and a
//! rename. It can be killed, repeated and started twice without harm.

use std::io::Write;
use std::{fs, thread, time::Duration};

fn main() {
    let input = fs::read_to_string("in.txt").unwrap_or_else(|error| {
        eprintln!("cannot read in.txt: {error}");
        std::process::exit(1);
    });
    let temporary = std::env::temp_dir().join(format!("good-{}.tmp", std::process::id()));
    let write = || -> std::io::Result<()> {
        let mut file = fs::File::create(&temporary)?;
        for line in input.lines() {
            writeln!(file, "{}", line.to_uppercase())?;
            thread::sleep(Duration::from_millis(5));
        }
        file.sync_all()?;
        fs::rename(&temporary, "out.txt")
    };
    if let Err(error) = write() {
        eprintln!("cannot write out.txt: {error}");
        std::process::exit(1);
    }
    let _ = writeln!(std::io::stdout(), "done");
}
