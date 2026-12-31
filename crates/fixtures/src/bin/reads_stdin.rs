//! Copies standard input to `out.txt`. With `until-end` it waits for a line `end`, and
//! hangs if the input stops before that.

use std::io::BufRead;

fn main() -> std::io::Result<()> {
    let patient = std::env::args().nth(1).is_some_and(|mode| mode == "until-end");
    let mut text = String::new();
    let mut input = std::io::stdin().lock();
    while input.read_line(&mut text)? > 0 || (patient && !text.ends_with("end\n")) {
        if patient {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    let temporary = std::env::temp_dir().join("reads-stdin.tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, "out.txt")
}
