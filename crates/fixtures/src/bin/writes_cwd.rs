//! Known good: writes its working directory in several spellings, which must not count
//! as a difference between runs.

fn main() {
    let here = std::env::current_dir().unwrap().display().to_string();
    let text = format!("{here}\n{}\n{}\n", here.replace('\\', "/"), here.replace('\\', "\\\\"));
    let temporary = std::env::temp_dir().join(format!("where-{}.tmp", std::process::id()));
    std::fs::write(&temporary, &text).unwrap();
    std::fs::rename(&temporary, "where.txt").unwrap();
    print!("{text}");
}
