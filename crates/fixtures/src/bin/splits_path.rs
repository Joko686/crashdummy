//! Defect: builds the output path by splitting at spaces, like an unquoted `$PWD` in a
//! shell script.

fn main() {
    let here = std::env::current_dir().unwrap().display().to_string();
    let target = format!("{}/out.txt", here.split(' ').next().unwrap());
    let target = if here.contains(' ') { target } else { format!("{here}/out.txt") };
    if let Err(error) = std::fs::write(&target, "done\n") {
        eprintln!("cannot write {target}: {error}");
        std::process::exit(1);
    }
}
