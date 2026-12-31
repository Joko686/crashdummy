//! Needs `FIXTURE_SETTING` and says so when it is missing: an orderly refusal.

fn main() {
    if std::env::var_os("FIXTURE_SETTING").is_none() {
        eprintln!("error: FIXTURE_SETTING is not set");
        std::process::exit(2);
    }
    std::fs::write("out.txt", "done\n").unwrap();
}
