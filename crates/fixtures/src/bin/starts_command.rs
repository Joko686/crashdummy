//! Starts the given command and waits for it, like a front end that runs crashdummy.

fn main() {
    let mut args = std::env::args_os().skip(1);
    let program = args.next().expect("a program to start");
    std::process::Command::new(program).args(args).status().unwrap();
}
