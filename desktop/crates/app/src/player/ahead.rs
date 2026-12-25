//! The next episode, found, checked and lined up while this one still plays. Nobody waits for it then.

use super::{Beside, LAST, Player, Way};
use crate::sources::screen;
use futures::FutureExt as _;
use futures::channel::oneshot;
use futures::future::Shared;
use gpui::{Context, Window};
use polarity_backend::player::Segments;
use polarity_backend::sources::Following;
use std::time::{Duration, Instant};

/// So many seconds before the next episode is offered. Add-ons can take a while, and some people leave early.
const EARLY: f64 = 120.0;
/// How long after nothing was found it is worth another try.
const AGAIN: Duration = Duration::from_secs(60);

/// What the next episode will be played from. All who wait for it get the same answer.
pub type Coming = Shared<oneshot::Receiver<Option<Following>>>;

pub struct Ahead {
    video: String,
    begun: Instant,
    coming: Coming,
}

impl Ahead {
    /// What is known about this episode, or will be.
    pub fn about(self, video: &str) -> Option<Coming> {
        (self.video == video).then_some(self.coming)
    }
}

/// What came of it by now. The outer `None` is for nothing yet.
pub fn answer(coming: &Coming) -> Option<Option<Following>> {
    coming.clone().now_or_never().map(|found| found.ok().flatten())
}

/// From when on the next episode is looked for. `timing` is how long before the end it is offered, if not as the
/// credits begin, which may still be skipped by themselves.
fn begins(segments: &Segments, length: f64, timing: Option<f64>) -> f64 {
    let credits = segments.outro.map(|(start, _)| start).filter(|start| *start < length);
    let offered = length - timing.unwrap_or(LAST);
    // Half of a short one is early enough.
    (credits.unwrap_or(offered).min(offered) - EARLY).max(length / 2.0)
}

impl Player {
    /// Gets the next episode ready near the end of this one. It is asked with every second that is played.
    pub(super) fn look_ahead(&mut self, window: &Window, cx: &mut Context<Self>) {
        let timing = (self.settings.next_up_timing == "end").then_some(self.memory.offers_next.into());
        let is_time = self.length > 0.0 && self.position >= begins(&self.segments, self.length, timing);
        if !is_time || !self.goes_on || self.going.is_some() || !self.watch.has_sources() {
            return;
        }
        let Some(Beside::Episode(video)) = self.beside(Way::Next) else { return };
        if let Some(ahead) = self.ahead.as_ref().filter(|ahead| ahead.video == video.id) {
            match answer(&ahead.coming) {
                None => return,
                Some(Some(found)) if !found.is_old() => {
                    if let (Some(film), Some(mpv)) = (found.film(), &self.mpv) {
                        let from = self.left_at(&self.watch.id, &video.id, cx);
                        mpv.line_up(film, Some(from));
                    }
                    return;
                }
                Some(None) if ahead.begun.elapsed() < AGAIN => return,
                Some(_) => {}
            }
        }
        let backend = self.store.read(cx).backend.clone();
        if backend.downloaded(&video.id).is_some() {
            return;
        }
        let (kind, last) = (self.watch.title.kind, self.watch.source.clone());
        let others = if self.memory.tries_others { super::OTHERS } else { 0 };
        let keeps = self.memory.keeps_release;
        let coming = backend.find_following(kind, &video.id, last, screen(window, cx), keeps, others).shared();
        self.ahead = Some(Ahead { video: video.id.clone(), begun: Instant::now(), coming });
        // Its intro and its subtitles are asked for again when it plays, and are known by then.
        let core = backend.core.clone();
        backend.spawn(async move {
            futures::join!(core.skip_segments(&video.id).map(drop), core.subtitles(kind.name(), &video.id).map(drop));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_episode_is_looked_for_before_it_is_offered() {
        let marked = Segments { outro: Some((1300.0, 1380.0)), ..Segments::default() };
        let plain = Segments::default();
        assert_eq!(begins(&marked, 1400.0, None), 1180.0, "before the credits");
        assert_eq!(begins(&plain, 1400.0, None), 1250.0, "nobody knows where they begin");
        assert_eq!(begins(&marked, 1400.0, Some(15.0)), 1180.0, "the credits may be skipped by themselves");
        assert_eq!(begins(&plain, 1400.0, Some(60.0)), 1220.0);
        assert_eq!(begins(&marked, 1200.0, None), 1050.0, "the marks are of a longer cut");
        assert_eq!(begins(&plain, 200.0, None), 100.0, "a short one is not looked past at once");
    }

    #[test]
    fn all_who_wait_get_the_same_answer() {
        let (told, coming) = oneshot::channel();
        let ahead = Ahead { video: "tt1:1:2".into(), begun: Instant::now(), coming: coming.shared() };
        let coming = ahead.about("tt1:1:2").expect("it is about this one");
        assert!(answer(&coming).is_none(), "nothing is known yet");
        told.send(None).ok();
        assert!(matches!(answer(&coming), Some(None)));
        assert!(matches!(answer(&coming), Some(None)));
        let (told, coming) = oneshot::channel();
        drop(told);
        let ahead = Ahead { video: "tt1:1:2".into(), begun: Instant::now(), coming: coming.shared() };
        assert!(matches!(answer(&ahead.coming), Some(None)), "one that ends counts as nothing");
        assert!(ahead.about("tt1:1:3").is_none());
    }
}
