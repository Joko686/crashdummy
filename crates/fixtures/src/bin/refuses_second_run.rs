//! Defect: fails when its output directory already exists.

fn main() {
    if let Err(error) = std::fs::create_dir("out") {
        eprintln!("cannot create out: {error}");
        std::process::exit(1);
    }
}
