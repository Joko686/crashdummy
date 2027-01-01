//! How an app shows that it has started and can be used.

use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ready {
    /// Something accepts connections on this port of the computer itself.
    Port(u16),
    /// A window is open, whose title contains this text.
    Window(Option<String>),
    /// This file is new or has changed. Relative to the working directory, or `~/...`.
    File(String),
    /// The app has printed this.
    Text(String),
}

impl FromStr for Ready {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let (kind, value) = text.split_once(':').unwrap_or((text, ""));
        match (kind, value) {
            ("window", _) if !cfg!(windows) => {
                Err("windows are only recognised on Windows; use port:, file: or text:".to_owned())
            }
            ("window", "") => Ok(Ready::Window(None)),
            ("window", title) => Ok(Ready::Window(Some(title.to_owned()))),
            ("port", number) => match number.parse() {
                Ok(port @ 1..) => Ok(Ready::Port(port)),
                _ => Err("expected a port number, as in port:8080".to_owned()),
            },
            ("file", path) if !path.is_empty() => Ok(Ready::File(path.to_owned())),
            ("text", words) if !words.is_empty() => Ok(Ready::Text(words.to_owned())),
            _ => {
                Err("expected port:<number>, window, window:<title>, file:<path> or text:<output>".to_owned())
            }
        }
    }
}

/// As on the command line.
impl fmt::Display for Ready {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ready::Port(port) => write!(f, "port:{port}"),
            Ready::Window(None) => f.write_str("window"),
            Ready::Window(Some(title)) => write!(f, "window:{title}"),
            Ready::File(path) => write!(f, "file:{path}"),
            Ready::Text(words) => write!(f, "text:{words}"),
        }
    }
}

impl Ready {
    /// What did not happen, for messages: `no window opened`.
    pub fn missing(&self) -> String {
        match self {
            Ready::Port(port) => format!("port {port} did not open"),
            Ready::Window(None) => "no main window opened".to_owned(),
            Ready::Window(Some(title)) => format!("no window with \"{title}\" in its title opened"),
            Ready::File(path) => format!("{path} was not written"),
            Ready::Text(words) => format!("it did not print \"{words}\""),
        }
    }

    /// The file to look at, if it is one.
    pub fn file(&self, work: &Path, home: &Path) -> Option<PathBuf> {
        let Ready::File(path) = self else { return None };
        Some(match path.strip_prefix("~/").or_else(|| path.strip_prefix(r"~\")) {
            Some(rest) => home.join(rest),
            None => work.join(path),
        })
    }
}

/// Changes with nearly every write to the file. `None` if there is no file.
pub type Stamp = Option<(u64, Option<SystemTime>)>;

pub fn stamp(path: &Path) -> Stamp {
    std::fs::metadata(path).ok().map(|data| (data.len(), data.modified().ok()))
}

/// How the file is before the start. It was copied a moment ago, and some systems count time in
/// steps of several milliseconds, so a quick write would otherwise go unnoticed.
pub fn stamp_before(path: &Path) -> Stamp {
    if let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now() - Duration::from_secs(60));
    }
    stamp(path)
}

/// Does anybody accept connections? Only ever asks this computer.
pub fn port_is_open(port: u16) -> bool {
    let addresses =
        [SocketAddr::from((Ipv4Addr::LOCALHOST, port)), SocketAddr::from((Ipv6Addr::LOCALHOST, port))];
    // Windows tries a closed port for two seconds before it gives up.
    addresses.iter().any(|address| TcpStream::connect_timeout(address, Duration::from_millis(150)).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_survives_being_written_and_read() {
        for text in ["port:8080", "file:server.pid", "file:~/app/ready", "text:listening on: 1"] {
            assert_eq!(text.parse::<Ready>().unwrap().to_string(), text);
        }
        for text in ["window", "window:My app: start"] {
            assert_eq!(
                text.parse::<Ready>().map(|ready| ready.to_string()).ok(),
                cfg!(windows).then(|| text.to_owned())
            );
        }
    }

    #[test]
    fn mistakes_are_explained() {
        for text in ["", "port", "port:0", "port:99999", "port:http", "file:", "text:", "url:x"] {
            assert!(text.parse::<Ready>().unwrap_err().starts_with("expected"), "{text}");
        }
    }

    #[test]
    fn the_same_content_written_again_is_a_change() {
        let file = std::env::temp_dir().join(format!("crashdummy-stamp-{}", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        let before = stamp_before(&file);
        std::fs::write(&file, "x").unwrap();
        let after = stamp(&file);
        std::fs::remove_file(&file).unwrap();
        assert!(before.is_some() && after.is_some() && before != after);
    }

    #[test]
    fn an_open_port_is_noticed() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(port_is_open(port));
        drop(listener);
        assert!(!port_is_open(port));
    }
}
