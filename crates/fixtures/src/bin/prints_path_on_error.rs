//! Defect: panics when it cannot write, and names the full path in the message.

fn main() {
    let path = std::env::current_dir().unwrap().join("out.txt");
    if let Err(error) = std::fs::write(&path, "x") {
        panic!("cannot write {}: {error}", path.display());
    }
}
