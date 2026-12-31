//! Known good: writes its working directory in several spellings, which must not count
//! as a difference between runs.

fn main() {
    let here = std::env::current_dir().unwrap().display().to_string();
    let text = format!("{here}\n{}\n{}\n", here.replace('\\', "/"), here.replace('\\', "\\\\"));
    std::fs::write("where.txt", &text).unwrap();
    print!("{text}");
}
