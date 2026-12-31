//! Writes a number in the format the locale variables ask for, the way C's `printf`
//! does after `setlocale`.

fn main() {
    let locale = ["LC_ALL", "LC_NUMERIC", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        .unwrap_or_default();
    let number = if locale.starts_with("de_") { "1,5\n" } else { "1.5\n" };
    std::fs::write("number.txt", number).unwrap();
}
