//! What only matters with `--app`.

use std::time::Duration;

use super::ready::Ready;

#[derive(Debug, Clone)]
pub struct AppOptions {
    pub ready: Ready,
    /// Shell command that uses the app once it is ready.
    pub exercise: Option<String>,
    /// How long the app may take to end after it was asked to.
    pub stop_timeout: Duration,
}

pub const STOP_TIMEOUT: Duration = Duration::from_secs(10);

impl AppOptions {
    pub fn new(ready: Ready) -> Self {
        AppOptions { ready, exercise: None, stop_timeout: STOP_TIMEOUT }
    }
}
