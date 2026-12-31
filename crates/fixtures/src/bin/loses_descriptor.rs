//! Defect on Unix: opens `out.txt` and then closes descriptor 0, because it does not
//! need standard input. If there is no standard input, that number belongs to `out.txt`,
//! and the result is lost without an error.
//!
//! A normal Rust program is safe, since the runtime opens the null device in place of a
//! missing descriptor before `main`. So this one has a C `main`.
#![cfg_attr(unix, no_main)]

#[cfg(unix)]
#[unsafe(no_mangle)]
pub extern "C" fn main(_count: i32, _arguments: *const *const u8) -> i32 {
    use std::io::Write;
    use std::os::fd::FromRawFd;

    let mut out = std::fs::File::create("out.txt").unwrap();
    // SAFETY: not safe at all, which is the defect.
    drop(unsafe { std::fs::File::from_raw_fd(0) });
    let _ = out.write_all(b"result\n");
    // It may be closed already.
    std::mem::forget(out);
    0
}

#[cfg(not(unix))]
fn main() {
    std::fs::write("out.txt", "result\n").unwrap();
}
