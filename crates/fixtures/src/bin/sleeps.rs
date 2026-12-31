//! Sleeps for the given number of milliseconds.

fn main() {
    let millis = std::env::args().nth(1).and_then(|m| m.parse().ok()).unwrap_or(60_000);
    std::thread::sleep(std::time::Duration::from_millis(millis));
}
