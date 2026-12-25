//! Lets the screen show as many pictures in a second as go well with a film.

#[cfg(windows)]
#[path = "screen/rate.rs"]
mod system;

/// The others don't let an app change it. There it goes on at its own pace.
#[cfg(not(windows))]
mod system {
    use tokio::sync::oneshot;

    pub struct Screen;

    impl Screen {
        pub fn new() -> Self {
            Self
        }

        pub fn fit(&self, _: isize, _: f64) -> oneshot::Receiver<bool> {
            oneshot::channel().1
        }

        pub fn restore(&self) {}
    }
}

pub use system::Screen;
