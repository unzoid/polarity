//! Glass bends and blurs what is behind it, but a film is drawn by mpv, in a program of its own. So mpv
//! loads this library, which copies the frame that is on the screen into a texture both programs know.
//! Nothing leaves the graphics card, and nothing is copied while no glass asks for it.
//!
//! Where no other program can draw into a window of the app, mpv is a part of it instead (`inside`), and
//! the glass sees the film like everything else.

#[cfg(windows)]
mod below;
#[cfg(any(not(windows), feature = "inside"))]
pub mod inside;
#[cfg(windows)]
mod plugin;
#[cfg(windows)]
mod shared;

#[cfg(windows)]
pub use below::{Film, Frame, LIBRARY, Light, VARIABLE};
