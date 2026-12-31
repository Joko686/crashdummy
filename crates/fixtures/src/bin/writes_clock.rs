//! Not deterministic: writes the current time in whole seconds.

fn main() {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    std::fs::write("stamp.txt", now.as_secs().to_string()).unwrap();
}
