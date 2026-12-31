//! Defect: converts its own path to ASCII, replacing everything else with `?`.

fn main() {
    let here = std::env::current_dir().unwrap().display().to_string();
    let ascii: String = here.chars().map(|c| if c.is_ascii() { c } else { '?' }).collect();
    let target = format!("{ascii}/out.txt");
    if let Err(error) = std::fs::write(&target, "done\n") {
        eprintln!("cannot write {target}: {error}");
        std::process::exit(1);
    }
}
