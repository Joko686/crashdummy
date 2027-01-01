//! Defect: writes `out-<user>.txt` slowly and in place, so a kill leaves half a file.
//! Names the user, the computer and several paths in the file and on both streams, the
//! way real tools do, to test that a failure bundle contains none of them.

use std::io::Write;
use std::{env, fs, thread, time::Duration};

fn main() -> std::io::Result<()> {
    let variable = |names: [&str; 2]| names.into_iter().find_map(|n| env::var(n).ok()).unwrap_or_default();
    let user = variable(["USERNAME", "USER"]);
    let computer = variable(["COMPUTERNAME", "HOSTNAME"]);
    let home = variable(["USERPROFILE", "HOME"]);
    let here = env::current_dir()?.display().to_string();
    let forward = home.replace('\\', "/");
    let line = format!(
        "{user}@{computer} home {home} or {forward} or {} or file:///{} in {here}",
        home.replace('\\', r"\\"),
        forward.replace(' ', "%20"),
    );
    println!("{line}");
    eprintln!("{line}");
    // As Windows tools print when they ignore the code page: UTF-16 without a mark.
    let wide: Vec<u8> = line.encode_utf16().flat_map(u16::to_le_bytes).collect();
    std::io::stderr().write_all(&wide)?;

    let mut file = fs::File::create(format!("out-{user}.txt"))?;
    for number in 0..20 {
        writeln!(file, "row {number} of {user} in {home}")?;
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
