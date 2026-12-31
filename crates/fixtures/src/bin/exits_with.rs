//! Ends with the exit code given as the first argument.

fn main() {
    let code = std::env::args().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    eprintln!("exiting with {code}");
    std::process::exit(code);
}
