//! What frames cost, for an app that shows it to its user. Nothing is measured until
//! [`measure`] turns it on, and then it is read with [`Window::take_frame_costs`] and [`take_gpu`].
//!
//! [`Window::take_frame_costs`]: crate::Window::take_frame_costs

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crate::Instant;

/// A frame that was handed to the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameCost {
    /// When it was handed over.
    pub at: Instant,
    /// How long the main thread worked on it.
    pub work: Duration,
    /// Whether it was wanted right after the one before, as while something moves.
    pub follows: bool,
}

static IS_ON: AtomicBool = AtomicBool::new(false);
/// How many nanoseconds the graphics chip took for how many frames since somebody asked.
static GPU: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
/// How many bytes of its memory this program has.
static GPU_MEMORY: AtomicU64 = AtomicU64::new(0);

/// Begins or ends measuring.
pub fn measure(is_on: bool) {
    take_gpu();
    IS_ON.store(is_on, Ordering::Relaxed);
}

/// Whether anybody wants to know.
pub fn is_on() -> bool {
    IS_ON.load(Ordering::Relaxed)
}

/// For a renderer: how long the graphics chip took for a frame.
pub fn tell_gpu(time: Duration) {
    GPU[0].fetch_add(time.as_nanos() as u64, Ordering::Relaxed);
    GPU[1].fetch_add(1, Ordering::Relaxed);
}

/// For a renderer: how many bytes of graphics memory this program has.
pub fn tell_gpu_memory(bytes: u64) {
    GPU_MEMORY.store(bytes, Ordering::Relaxed);
}

/// How long the graphics chip took for a frame, on average since the last call. `None` if there was no
/// frame, or the chip can't tell.
pub fn take_gpu() -> Option<Duration> {
    let [time, count] = [&GPU[0], &GPU[1]].map(|number| number.swap(0, Ordering::Relaxed));
    Some(Duration::from_nanos(time.checked_div(count)?))
}

/// How many bytes of graphics memory this program has. `None` where the renderer doesn't know.
pub fn gpu_memory() -> Option<u64> {
    Some(GPU_MEMORY.load(Ordering::Relaxed)).filter(|bytes| *bytes > 0)
}
