//! A small glob matcher for `--ignore` and `--exclude`.
//!
//! `?` matches one character, `*` any run without `/`, `**` any run including `/`.
//! A pattern without `/` matches the name of a file or directory at any depth, and
//! a match on a directory covers everything below it.

/// Does `pattern` cover `path` (relative, `/`-separated)?
pub fn covers(pattern: &str, path: &str) -> bool {
    let pattern = pattern.replace('\\', "/");
    let pattern = pattern.trim_start_matches("./").trim_end_matches('/');
    if pattern.is_empty() {
        return false;
    }
    if pattern.contains('/') {
        let pattern = pattern.trim_start_matches('/');
        prefixes(path).any(|prefix| matches(pattern.as_bytes(), prefix.as_bytes()))
    } else {
        path.split('/').any(|name| matches(pattern.as_bytes(), name.as_bytes()))
    }
}

/// `a/b/c` gives `a`, `a/b`, `a/b/c`.
fn prefixes(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(at, _)| &path[..at]).chain(std::iter::once(path))
}

/// Dynamic programming over (pattern, text), so hostile patterns stay polynomial.
fn matches(pattern: &[u8], text: &[u8]) -> bool {
    let mut row = vec![false; text.len() + 1];
    row[0] = true;
    let mut at = 0;
    while at < pattern.len() {
        let mut next = vec![false; text.len() + 1];
        match pattern[at] {
            b'*' => {
                let deep = pattern.get(at + 1) == Some(&b'*');
                let mut open = false;
                for i in 0..=text.len() {
                    if i > 0 && text[i - 1] == b'/' && !deep {
                        open = false;
                    }
                    open |= row[i];
                    next[i] = open;
                }
                if deep {
                    at += 1;
                    // `**/x` also matches a plain `x`.
                    if pattern.get(at + 1) == Some(&b'/') {
                        at += 1;
                        let starts = row.clone();
                        let mut after = vec![false; text.len() + 1];
                        for i in 0..=text.len() {
                            after[i] = starts[i] || (i > 0 && text[i - 1] == b'/' && next[i - 1]);
                        }
                        next = after;
                    }
                }
            }
            b'?' => {
                // One character, not one byte: skip UTF-8 continuation bytes.
                for i in 0..text.len() {
                    if row[i] && text[i] != b'/' {
                        let mut end = i + 1;
                        while end < text.len() && text[end] & 0xC0 == 0x80 {
                            end += 1;
                        }
                        next[end] = true;
                    }
                }
            }
            literal => {
                for i in 0..text.len() {
                    next[i + 1] = row[i] && text[i] == literal;
                }
            }
        }
        row = next;
        at += 1;
    }
    row[text.len()]
}

#[cfg(test)]
mod tests {
    use super::covers;

    #[test]
    fn plain_names_match_at_any_depth_and_cover_children() {
        assert!(covers("target", "target"));
        assert!(covers("target", "a/target/debug/x"));
        assert!(!covers("target", "targets"));
        assert!(covers("*.log", "logs/run.log"));
        assert!(!covers("*.log", "logs/run.log.txt"));
    }

    #[test]
    fn patterns_with_a_slash_are_anchored() {
        assert!(covers("out/*.txt", "out/a.txt"));
        assert!(!covers("out/*.txt", "out/deep/a.txt"));
        assert!(!covers("out/*.txt", "x/out/a.txt"));
        assert!(covers("out/", "out/a.txt"));
        assert!(covers("./out/a.txt", "out/a.txt"));
    }

    #[test]
    fn double_star_crosses_directories() {
        assert!(covers("out/**/a.txt", "out/a.txt"));
        assert!(covers("out/**/a.txt", "out/x/y/a.txt"));
        assert!(!covers("out/**/a.txt", "out/xa.txt"));
        assert!(covers("out/**", "out/x/y"));
    }

    #[test]
    fn question_mark_is_one_character_even_when_multibyte() {
        assert!(covers("?.txt", "ä.txt"));
        assert!(!covers("?.txt", "ab.txt"));
    }

    #[test]
    fn empty_and_hostile_patterns_are_harmless() {
        assert!(!covers("", "a"));
        assert!(!covers("/", "a"));
        let hostile = "*a".repeat(200) + "b";
        assert!(!covers(&hostile, &"a".repeat(2000)));
    }
}
