//! What only matters with `--app`.

use std::path::PathBuf;
use std::time::Duration;

use super::ready::Ready;

#[derive(Debug, Clone)]
pub struct AppOptions {
    pub ready: Ready,
    /// Shell command that uses the app once it is ready.
    pub exercise: Option<String>,
    /// Settings of the user that the app gets a copy of.
    pub data: Vec<PathBuf>,
    /// How long the app may take to end after it was asked to.
    pub stop_timeout: Duration,
}

pub const STOP_TIMEOUT: Duration = Duration::from_secs(10);

impl AppOptions {
    pub fn new(ready: Ready) -> Self {
        AppOptions { ready, exercise: None, data: Vec::new(), stop_timeout: STOP_TIMEOUT }
    }
}
