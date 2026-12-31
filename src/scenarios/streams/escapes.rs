//! Finds terminal control sequences in output.

use crate::crash::printable;

const ESC: u8 = 0x1b;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Escape {
    /// Where it starts.
    pub at: usize,
    length: usize,
    /// Sets a text or background colour. Bold, reset, cursor and title do not.
    pub colour: bool,
}

/// All complete CSI (`ESC [`) and OSC (`ESC ]`) sequences.
pub fn scan(output: &[u8]) -> Vec<Escape> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 1 < output.len() {
        let rest = &output[at..];
        let length = match rest {
            [ESC, b'[', tail @ ..] => control(tail),
            [ESC, b']', tail @ ..] => command(tail),
            _ => None,
        };
        if let Some(length) = length {
            let body = &rest[2..2 + length];
            let colour = rest[1] == b'[' && body.ends_with(b"m") && sets_colour(&body[..length - 1]);
            found.push(Escape { at, length: length + 2, colour });
            at += length + 2;
        } else {
            at += 1;
        }
    }
    found
}

pub fn has_colour(output: &[u8]) -> bool {
    scan(output).iter().any(|escape| escape.colour)
}

/// Length of parameters and final byte.
fn control(tail: &[u8]) -> Option<usize> {
    let end = tail.iter().position(|byte| !(0x20..=0x3f).contains(byte))?;
    (0x40..=0x7e).contains(&tail[end]).then_some(end + 1)
}

/// Length up to the terminator, BEL or `ESC \`.
fn command(tail: &[u8]) -> Option<usize> {
    let end = tail.iter().position(|&byte| byte < 0x20)?;
    match tail[end..] {
        [0x07, ..] => Some(end + 1),
        [ESC, b'\\', ..] => Some(end + 2),
        _ => None,
    }
}

/// `parameters` is what stands between `ESC [` and `m`.
fn sets_colour(parameters: &[u8]) -> bool {
    parameters
        .split(|byte| matches!(byte, b';' | b':'))
        .filter_map(|number| std::str::from_utf8(number).ok()?.parse::<u8>().ok())
        .any(|number| matches!(number, 30..=38 | 40..=48 | 90..=97 | 100..=107))
}

/// Random bytes contain "sequences" by chance, so only text is worth a look.
pub fn is_text(output: &[u8]) -> bool {
    // The capture may have stopped in the middle of a character.
    let valid = std::str::from_utf8(output).map_or_else(|error| error.error_len().is_none(), |_| true);
    valid && !output.contains(&0)
}

/// The text from the sequence to the end of the line, with the escape character as `\e`.
/// Sequences other than text attributes are left out: a Windows terminal puts its own
/// cursor moves and window titles everywhere.
pub fn excerpt(output: &[u8], escape: Escape) -> String {
    let line = output[escape.at..].split(|&byte| byte == b'\n').next().unwrap_or_default();
    let mut shown = Vec::new();
    let mut at = 0;
    for other in scan(line).into_iter().filter(|e| e.at > 0 && !line[e.at..e.at + e.length].ends_with(b"m")) {
        shown.extend_from_slice(&line[at..other.at]);
        at = other.at + other.length;
    }
    shown.extend_from_slice(&line[at..]);
    printable(&String::from_utf8_lossy(&shown).replace('\u{1b}', "\\e"), 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_colour_from_other_sequences() {
        for colour in ["\x1b[31mx", "\x1b[1;92m", "\x1b[38;5;200m", "\x1b[48:2::1:2:3m", "\x1b[0;44m"] {
            assert!(has_colour(colour.as_bytes()), "{colour:?}");
        }
        for other in
            ["\x1b[0m", "\x1b[1m", "\x1b[m", "\x1b[39;49m", "\x1b[2J", "\x1b[31;1H", "\x1b]0;31m\x07"]
        {
            assert!(!has_colour(other.as_bytes()), "{other:?}");
            assert_eq!(scan(other.as_bytes()).len(), 1, "{other:?}");
        }
    }

    #[test]
    fn incomplete_sequences_and_plain_text_are_nothing() {
        for text in ["", "\x1b", "\x1b[", "\x1b[31", "[31m", "\x1b[31\n", "\x1b]0;title\n", "ü \x1bx"] {
            assert_eq!(scan(text.as_bytes()), [], "{text:?}");
        }
    }

    #[test]
    fn binary_output_is_recognised() {
        assert!(is_text("grün\x1b[31m".as_bytes()) && is_text(b"") && is_text(b"cut \xc3"));
        assert!(!is_text(b"\x1f\x8b\x08") && !is_text(b"a\0b"));
    }

    #[test]
    fn an_excerpt_shows_the_sequence_and_stays_on_its_line() {
        let output = b"one\ntwo \x1b[31mred\x1b[0m\nthree";
        assert_eq!(excerpt(output, scan(output)[0]), "\\e[31mred\\e[0m");
        let output = b"\x1b[31m\x1b[Hred\x1b]0;title\x07 \x1b[mend";
        assert_eq!(excerpt(output, scan(output)[0]), "\\e[31mred \\e[mend");
        assert_eq!(excerpt(b"\x1b[2Jx", scan(b"\x1b[2Jx")[0]), "\\e[2Jx");
    }
}
