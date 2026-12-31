//! Defect: prints a wrong result, and reports success, if its directory has a space in
//! its name or if there is no home directory. With `clock`, prints something new each time.

fn main() {
    if std::env::args().nth(1).as_deref() == Some("clock") {
        println!("{:?}", std::time::SystemTime::now());
        return;
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let wrong = home.is_none() || std::env::current_dir().unwrap().to_string_lossy().contains(' ');
    println!("reading");
    println!("total: {}", if wrong { "NaN" } else { "42" });
    // Meant to follow the setting, so it is not a defect.
    println!("zone: {}", std::env::var("TZ").unwrap_or_default());
}
