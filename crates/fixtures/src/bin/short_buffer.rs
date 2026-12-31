//! Defect: assumes that no path is longer than 150 characters.

fn main() {
    let here = std::env::current_dir().unwrap();
    assert!(here.as_os_str().len() <= 150, "path does not fit into the buffer");
    std::fs::write("out.txt", "done\n").unwrap();
}
