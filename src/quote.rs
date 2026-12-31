//! Turns arguments back into a command line the user can paste into their shell.

/// Quotes one argument for display and for reproduce commands.
pub fn arg(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || "-_./:=+,@%".contains(c) || (cfg!(windows) && c == '\\'));
    if plain {
        text.to_owned()
    } else if cfg!(windows) {
        // Works in cmd and, for arguments without `$`, backticks and quotes, in PowerShell.
        let mut quoted = String::from('"');
        let mut backslashes = 0;
        for c in text.chars() {
            match c {
                '\\' => backslashes += 1,
                '"' => {
                    quoted.extend(std::iter::repeat_n('\\', backslashes + 1));
                    backslashes = 0;
                }
                _ => backslashes = 0,
            }
            quoted.push(c);
        }
        quoted.extend(std::iter::repeat_n('\\', backslashes));
        quoted.push('"');
        quoted
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

pub fn line<S: AsRef<str>>(args: impl IntoIterator<Item = S>) -> String {
    args.into_iter().map(|a| arg(a.as_ref())).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_arguments_stay_as_they_are() {
        assert_eq!(line(["cargo", "build", "--jobs=4"]), "cargo build --jobs=4");
    }

    #[test]
    #[cfg(unix)]
    fn special_arguments_are_quoted() {
        assert_eq!(arg("a b"), "'a b'");
        assert_eq!(arg("it's"), r"'it'\''s'");
        assert_eq!(arg(""), "''");
    }

    #[test]
    #[cfg(windows)]
    fn special_arguments_are_quoted() {
        assert_eq!(arg("a b"), "\"a b\"");
        assert_eq!(arg(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(arg(r"C:\a b\"), r#""C:\a b\\""#);
        assert_eq!(arg(""), "\"\"");
    }
}
