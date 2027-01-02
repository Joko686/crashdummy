//! Tells an orderly error message from an unhandled crash.

use crate::runner::{Exit, Finished};

/// Why this run looks like a crash rather than a handled error, if it does.
pub fn signature(run: &Finished) -> Option<String> {
    match run.exit {
        Exit::Signal(number) => return signal(number),
        // Windows reports unhandled exceptions as NTSTATUS codes with severity "error".
        Exit::Code(code) if cfg!(windows) && (0xC000_0000..0xD000_0000).contains(&(code as u32)) => {
            let code = code as u32;
            // STATUS_CONTROL_C_EXIT is the ordinary way to end on Ctrl-C.
            if code != 0xC000_013A {
                return Some(format!("crashed with exception 0x{code:08X}"));
            }
        }
        _ => {}
    }
    let stderr = String::from_utf8_lossy(&run.stderr);
    let lines: Vec<&str> = stderr.lines().map(str::trim_end).collect();
    lines.iter().enumerate().find_map(|(index, line)| {
        let below = &lines[index + 1..];
        if let Some(message) = node(line, below) {
            return Some(format!("unhandled error: {}", printable(message, 120)));
        }
        let start = line.trim_start();
        let trace = (start.starts_with("thread '") && start.contains("panicked at"))
            || line.starts_with("panic: ")
            || line.starts_with("fatal error: all goroutines")
            || line.starts_with("Traceback (most recent call last)")
            || line.starts_with("Exception in thread \"")
            || line.starts_with("Unhandled exception")
            || line.starts_with("terminate called after throwing")
            || (start.starts_with("throw ") && stderr.contains("\n    at "));
        let message = || message(start, below).unwrap_or(start);
        trace.then(|| format!("unhandled error: {}", printable(message(), 120)))
    })
}

/// What went wrong, if Node.js reports here that nobody caught an error. It names the place,
/// shows the line of source and a caret below it, then the error, and at the end its version.
fn node<'a>(place: &str, below: &[&'a str]) -> Option<&'a str> {
    let (file, line) = place.rsplit_once(':')?;
    let [_source, caret, rest @ ..] = below else { return None };
    if line.parse::<u32>().is_err() || caret.is_empty() || !caret.trim_start().chars().all(|c| c == '^') {
        return None;
    }
    // A program that catches a syntax error in a file of its own and prints the stack shows
    // the same, except for the version. Places inside Node.js are only named in reports.
    let version =
        |line: &&str| line.strip_prefix("Node.js v").is_some_and(|v| v.starts_with(char::is_numeric));
    if !file.starts_with("node:") && !rest.iter().any(version) {
        return None;
    }
    rest.iter().find(|line| !line.is_empty()).copied()
}

/// The line that says what went wrong. These runtimes print it below the first line.
fn message<'a>(first: &str, below: &[&'a str]) -> Option<&'a str> {
    let unindented = |line: &&str| !line.is_empty() && !line.starts_with(char::is_whitespace);
    let mut below = below.iter().copied();
    if first.starts_with("thread '") && first.ends_with(':') {
        below.next().filter(|line| !line.trim().is_empty() && !line.starts_with("note: "))
    } else if first.starts_with("Traceback") {
        below.find(unindented)
    } else if first.starts_with("throw ") {
        below.find(|line| unindented(line) && line.contains("Error"))
    } else {
        None
    }
}

fn signal(number: i32) -> Option<String> {
    #[cfg(unix)]
    {
        let name = match number {
            libc::SIGSEGV => "SIGSEGV",
            libc::SIGABRT => "SIGABRT",
            libc::SIGBUS => "SIGBUS",
            libc::SIGILL => "SIGILL",
            libc::SIGFPE => "SIGFPE",
            libc::SIGTRAP => "SIGTRAP",
            // Among others SIGPIPE, the normal end for a writer without a reader.
            _ => return None,
        };
        Some(format!("crashed with {name}"))
    }
    #[cfg(not(unix))]
    {
        let _ = number;
        None
    }
}

/// The last lines of stderr, for the details of a finding.
pub fn stderr_tail(run: &Finished, lines: usize) -> Vec<String> {
    let text = String::from_utf8_lossy(&run.stderr);
    let all: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    all[all.len().saturating_sub(lines)..]
        .iter()
        .map(|line| format!("stderr: {}", printable(line, 160)))
        .collect()
}

/// Removes control characters, so foreign output cannot disturb the terminal or report.
pub fn printable(text: &str, limit: usize) -> String {
    let mut clean = String::new();
    let mut chars = text.chars();
    let mut length = 0;
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // Skip a CSI sequence such as a colour code.
            if chars.as_str().starts_with('[') {
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
        } else if !c.is_control() || c == '\t' {
            if length == limit {
                clean.push('…');
                break;
            }
            clean.push(if c == '\t' { ' ' } else { c });
            length += 1;
        }
    }
    clean
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn run(exit: Exit, stderr: &str) -> Finished {
        Finished { exit, duration: Duration::ZERO, stdout: Vec::new(), stderr: stderr.into() }
    }

    #[test]
    fn recognises_common_crash_reports() {
        for text in [
            "thread 'main' panicked at src/main.rs:1:1:\nboom",
            "\nthread 'main' (123) panicked at src/main.rs:1:1:\nboom",
            "Traceback (most recent call last):\n  File",
            "/x/a.js:3\n    throw new Error('x')\n    ^\n\nError: x\n    at Object.<anonymous>",
            "panic: runtime error: index out of range",
        ] {
            assert!(signature(&run(Exit::Code(1), text)).is_some(), "{text}");
        }
    }

    #[test]
    fn names_the_message_and_not_the_heading() {
        for (text, message) in [
            ("thread 'main' panicked at src/main.rs:1:1:\nboom\nnote: run with", "boom"),
            (
                "thread 'main' panicked at 'boom', src/main.rs:1:1",
                "thread 'main' panicked at 'boom', src/main.rs:1:1",
            ),
            (
                "Traceback (most recent call last):\n  File \"a.py\", line 1\n    open(1)\nOSError: no\nbye",
                "OSError: no",
            ),
            ("Traceback (most recent call last):\n  File", "Traceback (most recent call last):"),
            ("a.js:3\n  throw new Error('x')\n  ^\n\nError: x\n    at Object.<anonymous>", "Error: x"),
        ] {
            assert_eq!(signature(&run(Exit::Code(1), text)), Some(format!("unhandled error: {message}")));
        }
    }

    #[test]
    fn handled_errors_are_not_crashes() {
        assert_eq!(signature(&run(Exit::Code(1), "error: cannot write: permission denied")), None);
        assert_eq!(signature(&run(Exit::Code(0), "")), None);
    }

    /// Written by Node.js 24.19.0, shortened.
    #[test]
    fn an_error_that_nobody_caught_in_node_is_a_crash() {
        for (text, message) in [
            (
                "node:fs:2483\n    return binding.writeFileUtf8(\n                   ^\n\n\
                 Error: EPERM: operation not permitted, open 'out.txt'\n    \
                 at Object.writeFileSync (node:fs:2483:20)\n    at Object.<anonymous> (/x/a.js:1:28) {\n  \
                 errno: -4048,\n  code: 'EPERM'\n}\n\nNode.js v24.19.0\n",
                "Error: EPERM: operation not permitted, open 'out.txt'",
            ),
            (
                "node:internal/url:840\r\n      href = bindingUrl.parse(input, base, true);\r\n    \
                 ^\r\n\r\nTypeError: Invalid URL\r\n    at new URL (node:internal/url:840:25)\r\n",
                "TypeError: Invalid URL",
            ),
            (
                "node:events:487\n      throw er; // Unhandled 'error' event\n      ^\n\n\
                 Error: EISDIR: illegal operation on a directory, open 'out'\nEmitted 'error' event on WriteStream instance at:\n    \
                 at emitErrorNT (node:internal/streams/destroy:170:8)\n",
                "Error: EISDIR: illegal operation on a directory, open 'out'",
            ),
            // A rejected promise, with something that is not an error.
            (
                "node:internal/process/promises:392\n      new UnhandledPromiseRejection(reason);\n      ^\n\n\
                 UnhandledPromiseRejection: The promise rejected with the reason \"no\".\n    \
                 at throwUnhandledRejectionsMode (node:internal/process/promises:392:7) {\n",
                "UnhandledPromiseRejection: The promise rejected with the reason \"no\".",
            ),
            // The places below are in the program itself.
            (
                "/x/a.js:1\nPromise.reject(new Error('boom'));\n               ^\n\nError: boom\n    \
                 at Object.<anonymous> (/x/a.js:1:16)\n\nNode.js v24.19.0\n",
                "Error: boom",
            ),
            (
                "C:\\x\\a.js:1\nconst o=null; o.x;\n                ^\n\n\
                 TypeError: Cannot read properties of null (reading 'x')\n    \
                 at Object.<anonymous> (C:\\x\\a.js:1:17)\n\nNode.js v24.19.0\n",
                "TypeError: Cannot read properties of null (reading 'x')",
            ),
            (
                "\n/x/a.js:1\nthrow 'text';\n^\ntext\n\
                 (Use `node --trace-uncaught ...` to show where the exception was thrown)\n\n\
                 Node.js v24.19.0\n",
                "text",
            ),
        ] {
            assert_eq!(signature(&run(Exit::Code(1), text)), Some(format!("unhandled error: {message}")));
        }
    }

    /// Also by Node.js 24.19.0, from programs that catch the error and print it.
    #[test]
    fn an_error_that_a_node_program_prints_is_handled() {
        for text in [
            "error: cannot write: EPERM: operation not permitted, open 'out.txt'\n",
            "Error: EPERM: operation not permitted, open 'out.txt'\n    \
             at Object.writeFileSync (node:fs:2483:20)\n    at Object.<anonymous> (/x/a.js:1:19) {\n  \
             errno: -4048,\n  code: 'EPERM'\n}\n",
            "cannot write, see\nnode:fs:2483\n",
            // The stack of a syntax error starts like a report, but the version is missing.
            "/x/settings.js:1\nlet x = ;\n        ^\n\nSyntaxError: Unexpected token ';'\n    \
             at wrapSafe (node:internal/modules/cjs/loader:1804:18)\n",
        ] {
            assert_eq!(signature(&run(Exit::Code(1), text)), None, "{text}");
        }
    }

    #[test]
    #[cfg(windows)]
    fn recognises_windows_exceptions() {
        assert!(signature(&run(Exit::Code(0xC000_0005_u32 as i32), "")).is_some());
        assert_eq!(signature(&run(Exit::Code(-1), "")), None);
    }

    #[test]
    fn printable_strips_escapes_and_shortens() {
        assert_eq!(printable("\u{1b}[31mred\u{1b}[0m\u{7}", 10), "red");
        assert_eq!(printable("abcdef", 3), "abc…");
        assert_eq!(printable("abc", 3), "abc");
    }
}
