//! Defect: does not look at the result of writing. With `silent` it notices the error
//! but ends without a word, which is the other way to leave the user guessing.
//! With a number it always ends with that exit code.

fn main() {
    let written = std::fs::write("out.txt", "done\n");
    if std::env::args().any(|arg| arg == "silent") && written.is_err() {
        std::process::exit(1);
    }
    println!("done");
    if let Some(code) = std::env::args().nth(1).and_then(|arg| arg.parse().ok()) {
        std::process::exit(code);
    }
}
