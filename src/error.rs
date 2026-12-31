use std::fmt;
use std::path::Path;

/// Everything that can stop crashdummy itself, as opposed to the program under test.
#[derive(Debug)]
pub enum Error {
    /// Ctrl-C. Unwinds to `main`, which cleans up and exits with 130.
    Interrupted,
    /// Anything else, already phrased for the user.
    Message(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn msg(text: impl Into<String>) -> Self {
        Error::Message(text.into())
    }

    /// Wraps an I/O error with what was being attempted and on which path.
    pub fn io(action: &str, path: &Path, source: &std::io::Error) -> Self {
        Error::Message(format!("cannot {action} {}: {source}", path.display()))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Interrupted => f.write_str("interrupted"),
            Error::Message(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for Error {}
