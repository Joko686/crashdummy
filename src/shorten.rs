//! Shortens paths in messages of the tested command. Reports are made to be shared, and
//! a temporary directory below the user's home says nothing except the user's name.

use std::path::Path;

pub struct Paths {
    /// Spellings of the directory with all sandboxes.
    root: Vec<String>,
    home: Vec<String>,
}

impl Paths {
    pub fn new(root: &Path) -> Self {
        let home = std::env::home_dir().filter(|home| home.components().count() > 1);
        Paths { root: spellings(root), home: home.map(|home| spellings(&home)).unwrap_or_default() }
    }

    /// `<root>/t0012/w/project/out.txt` becomes `<sandbox>/project/out.txt`, and the home
    /// directory becomes `~`.
    pub fn shorten(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for root in &self.root {
            let mut done = 0;
            while let Some(at) = find(&text[done..], root).map(|at| at + done) {
                let rest = &text[at + root.len()..];
                let end = text.len() - below_sandbox(rest).len();
                text.replace_range(at..end, "<sandbox>");
                done = at + "<sandbox>".len();
            }
        }
        for home in &self.home {
            let mut done = 0;
            while let Some(at) = find(&text[done..], home).map(|at| at + done) {
                let end = at + home.len();
                // `/home/anna` is not the beginning of `/home/annabel`.
                if text[end..].starts_with(|c: char| c.is_alphanumeric() || "-_.".contains(c)) {
                    done = end;
                } else {
                    text.replace_range(at..end, "~");
                    done = at + 1;
                }
            }
        }
        text
    }
}

/// Skips `/t0012` and `/w`, which are only ours.
pub(crate) fn below_sandbox(rest: &str) -> &str {
    let separator = |c: char| c == '/' || c == '\\';
    let mut left = rest;
    for (index, expected) in ["t", "w"].iter().enumerate() {
        let Some(name) = left.trim_start_matches(separator).strip_prefix(expected) else { return left };
        let end = name.find(|c: char| !c.is_ascii_digit()).unwrap_or(name.len());
        let after = &name[end..];
        let complete = after.is_empty() || !after.starts_with(|c: char| c.is_alphanumeric());
        if !left.starts_with(separator) || !complete || (index == 0) == (end == 0) {
            return left;
        }
        left = after;
    }
    left
}

fn spellings(path: &Path) -> Vec<String> {
    let native = path.to_string_lossy().into_owned();
    if !cfg!(windows) {
        return vec![native];
    }
    let forward = native.replace('\\', "/");
    let mut all = vec![native.replace('\\', r"\\"), native];
    if let Some((drive, rest)) = forward.split_once(':') {
        all.push(format!("/{}{rest}", drive.to_lowercase()));
    }
    all.push(forward);
    all
}

/// Windows paths are the same in any case; ASCII folding keeps all positions valid.
fn find(text: &str, path: &str) -> Option<usize> {
    if cfg!(windows) { text.to_ascii_lowercase().find(&path.to_ascii_lowercase()) } else { text.find(path) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> Paths {
        let base = if cfg!(windows) { r"C:\Users\anna" } else { "/home/anna" };
        Paths {
            root: spellings(&Path::new(base).join("tmp").join("crashdummy-1-a")),
            home: spellings(Path::new(base)),
        }
    }

    #[test]
    #[cfg(unix)]
    fn shortens_sandbox_and_home() {
        let paths = paths();
        let shorten = |text: &str| paths.shorten(text);
        assert_eq!(shorten("no /home/anna/tmp/crashdummy-1-a/t0012/w/app/x: y"), "no <sandbox>/app/x: y");
        assert_eq!(shorten("/home/anna/tmp/crashdummy-1-a/t0012/tmp/x"), "<sandbox>/tmp/x");
        assert_eq!(shorten("in /home/anna/.npm and /home/annabel"), "in ~/.npm and /home/annabel");
        assert_eq!(shorten("/home/anna"), "~");
    }

    #[test]
    #[cfg(windows)]
    fn shortens_sandbox_and_home() {
        let paths = paths();
        let shorten = |text: &str| paths.shorten(text);
        assert_eq!(shorten("no C:/Users/anna/tmp/crashdummy-1-a/t0012/w/app/x: y"), "no <sandbox>/app/x: y");
        assert_eq!(shorten(r"c:\users\ANNA\tmp\crashdummy-1-a\t0012\w\app"), r"<sandbox>\app");
        assert_eq!(shorten(r"C:\\Users\\anna\\tmp\\crashdummy-1-a\\t0012\\w\\app"), r"<sandbox>\\app");
        assert_eq!(shorten("/c/Users/anna/.npm"), "~/.npm");
        assert_eq!(shorten(r"C:\Users\annabel ä C:\Users\anna"), r"C:\Users\annabel ä ~");
    }

    #[test]
    fn other_text_stays() {
        for text in ["", "t0012/w", "ä plain message", "/tmp/other"] {
            assert_eq!(paths().shorten(text), text);
        }
    }
}
