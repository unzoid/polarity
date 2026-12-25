//! Where the film is seen: below everything the app draws.

#[cfg(windows)]
#[path = "video/below.rs"]
mod system;
#[cfg(not(windows))]
#[path = "video/inside.rs"]
mod system;

pub use system::*;
