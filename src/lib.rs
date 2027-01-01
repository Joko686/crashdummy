//! crashdummy runs a command under bad conditions and rates how well it copes.
//!
//! The flow: [`engine::run`] copies the working directory ([`sandbox`]), measures normal
//! runs ([`baseline`]), hands a [`context::Context`] to each [`scenario::Scenario`] and
//! collects everything in a [`model::Report`], which [`ui`] renders.

pub mod app;
pub mod baseline;
pub mod bundle;
pub mod cli;
pub mod context;
pub mod crash;
pub mod engine;
pub mod error;
pub mod evidence;
pub mod glob;
pub mod interrupt;
pub mod model;
pub mod options;
mod outside;
mod problems;
pub mod pty;
pub mod quote;
pub mod rating;
pub mod resolve;
pub mod runner;
pub mod sandbox;
pub mod scenario;
pub mod scenarios;
mod scrub;
mod shorten;
mod stale;
pub mod tree;
pub mod ui;
#[cfg(windows)]
mod winproc;

pub use error::{Error, Result};
