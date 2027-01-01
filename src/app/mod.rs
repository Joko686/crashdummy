//! Programs that keep running: desktop apps and servers.
//!
//! They store settings outside the working directory and are killed here on purpose, so
//! they run with a home directory of their own, and the system keeps them from writing
//! anywhere else ([`guard`]).

pub mod guard;
pub mod process;
