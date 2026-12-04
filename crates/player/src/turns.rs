//! Serializes ownership of the shared mpv instance across overlapping player loads and stops.

use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub struct Turns {
    asked: AtomicU64,
    loaded: AtomicU64,
}

impl Turns {
    pub fn ask(&self, owner: Option<u64>) {
        if let Some(o) = owner {
            self.asked.store(o, Ordering::SeqCst);
        }
    }

    pub fn wanted(&self, owner: Option<u64>) -> bool {
        owner.is_none_or(|o| self.asked.load(Ordering::SeqCst) == o)
    }

    pub fn opened(&self, owner: Option<u64>) {
        self.loaded.store(owner.unwrap_or(0), Ordering::SeqCst);
    }

    pub fn may_stop(&self, owner: Option<u64>) -> bool {
        owner.is_none_or(|o| {
            let has = self.loaded.load(Ordering::SeqCst);
            has == 0 || has == o
        })
    }

    pub fn stopped(&self) {
        self.stopped_by(None);
    }

    pub fn stopped_by(&self, owner: Option<u64>) {
        match owner {
            Some(o) => {
                let _ = self.loaded.compare_exchange(o, 0, Ordering::SeqCst, Ordering::SeqCst);
                let _ = self.asked.compare_exchange(o, 0, Ordering::SeqCst, Ordering::SeqCst);
            }
            None => {
                self.loaded.store(0, Ordering::SeqCst);
                self.asked.store(0, Ordering::SeqCst);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ownership_and_stops_track_active_player() {
        let t = Turns::default();
        assert!(t.may_stop(Some(1)));
        t.ask(Some(1));
        assert!(t.wanted(Some(1)));
        t.ask(Some(2));
        assert!(!t.wanted(Some(1)) && t.wanted(Some(2)));
        t.opened(Some(2));
        assert!(!t.may_stop(Some(1)) && t.may_stop(Some(2)));
        // Caller naming no player is never held back.
        assert!(t.wanted(None) && t.may_stop(None));
        t.ask(None);
        assert!(t.wanted(Some(2)));
    }

    #[test]
    fn stop_handover_and_preroll_cancel() {
        let t = Turns::default();
        t.ask(Some(1));
        t.opened(Some(1));
        t.ask(Some(2));
        assert!(t.may_stop(Some(1)));
        t.stopped_by(Some(1));
        assert!(t.wanted(Some(2)));
        t.opened(Some(2));
        assert!(!t.may_stop(Some(1)));

        let t = Turns::default();
        t.ask(Some(1));
        t.opened(Some(1));
        assert!(t.may_stop(Some(1)));
        t.stopped_by(Some(1));
        assert!(!t.wanted(Some(1)));
        t.ask(Some(3));
        t.opened(Some(3));
        t.stopped();
        assert!(!t.wanted(Some(3)));
    }
}
