//! Known good: writes its working directory in several spellings, which must not count
//! as a difference between runs.

fn main() {
    let here = std::env::current_dir().unwrap().display().to_string();
    let text = format!("{here}\n{}\n{}\n", here.replace('\\', "/"), here.replace('\\', "\\\\"));
    let temporary = std::env::temp_dir().join(format!("where-{}.tmp", std::process::id()));
    let written = std::fs::write(&temporary, &text).and_then(|()| std::fs::rename(&temporary, "where.txt"));
    // A handled error: a panic would rightly count against it in a read-only directory.
    if let Err(error) = written {
        eprintln!("cannot write where.txt: {error}");
        std::process::exit(1);
    }
    let _ = std::io::Write::write_all(&mut std::io::stdout(), text.as_bytes());
}
