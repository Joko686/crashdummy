//! Defect: does not look at the result of writing. With `silent` it notices the error
//! but ends without a word, which is the other way to leave the user guessing.

fn main() {
    let written = std::fs::write("out.txt", "done\n");
    if std::env::args().any(|arg| arg == "silent") && written.is_err() {
        std::process::exit(1);
    }
    println!("done");
}
