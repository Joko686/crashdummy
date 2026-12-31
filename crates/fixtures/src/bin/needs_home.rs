//! Defect: takes it for granted that there is a home directory.

fn main() {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    home.expect("no home directory");
    std::fs::write("out.txt", "done\n").unwrap();
}
