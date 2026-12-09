//! Serializes ownership of the shared mpv instance across overlapping player loads and stops.

use std::sync::{Mutex, PoisonError};

#[derive(Default)]
struct State {
    asked_owner: u64,
    asked_turn: u64,
    loaded_owner: u64,
    loaded_turn: u64,
    stopped_owner: u64,
    stopped_turn: u64,
}

#[derive(Default)]
pub struct Turns(Mutex<State>);

impl Turns {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn ask(&self, owner: Option<u64>) {
        self.ask_turn(owner, None);
    }

    pub fn ask_turn(&self, owner: Option<u64>, turn: Option<u64>) {
        let Some(o) = owner else { return };
        let t = turn.unwrap_or(0);
        let mut s = self.lock();
        // Ignore a late older load for the same owner after a newer load or stop already advanced its turn.
        if (s.asked_owner == o && t > 0 && t < s.asked_turn) || (s.stopped_owner == o && t > 0 && t <= s.stopped_turn) {
            return;
        }
        s.asked_owner = o;
        s.asked_turn = t;
    }

    pub fn wanted(&self, owner: Option<u64>) -> bool {
        self.wanted_turn(owner, None)
    }

    pub fn wanted_turn(&self, owner: Option<u64>, turn: Option<u64>) -> bool {
        let Some(o) = owner else { return true };
        let s = self.lock();
        if s.asked_owner != o {
            return false;
        }
        turn.is_none_or(|t| s.asked_turn == t)
    }

    pub fn opened(&self, owner: Option<u64>) {
        self.opened_turn(owner, None);
    }

    pub fn opened_turn(&self, owner: Option<u64>, turn: Option<u64>) {
        let mut s = self.lock();
        s.loaded_owner = owner.unwrap_or(0);
        s.loaded_turn = turn.unwrap_or(0);
    }

    pub fn has_loaded(&self) -> bool {
        self.lock().loaded_owner != 0
    }

    pub fn clear_loaded(&self) {
        let mut s = self.lock();
        s.loaded_owner = 0;
        s.loaded_turn = 0;
    }

    pub fn may_stop(&self, owner: Option<u64>) -> bool {
        self.may_stop_turn(owner, None)
    }

    pub fn may_stop_turn(&self, owner: Option<u64>, turn: Option<u64>) -> bool {
        let Some(o) = owner else { return true };
        let s = self.lock();
        if s.loaded_owner == 0 {
            return true;
        }
        if s.loaded_owner != o {
            return false;
        }
        turn.is_none_or(|t| s.loaded_turn <= t)
    }

    pub fn stopped(&self) {
        self.stopped_by_turn(None, None);
    }

    pub fn stopped_by(&self, owner: Option<u64>) {
        self.stopped_by_turn(owner, None);
    }

    pub fn stopped_by_turn(&self, owner: Option<u64>, turn: Option<u64>) {
        let mut s = self.lock();
        match owner {
            Some(o) => {
                if let Some(t) = turn {
                    if s.stopped_owner == o {
                        s.stopped_turn = s.stopped_turn.max(t);
                    } else {
                        s.stopped_owner = o;
                        s.stopped_turn = t;
                    }
                }
                if s.loaded_owner == o && turn.is_none_or(|t| s.loaded_turn <= t) {
                    s.loaded_owner = 0;
                    s.loaded_turn = 0;
                }
                if s.asked_owner == o && turn.is_none_or(|t| s.asked_turn <= t) {
                    s.asked_owner = 0;
                    s.asked_turn = 0;
                }
            }
            None => {
                s.loaded_owner = 0;
                s.loaded_turn = 0;
                s.asked_owner = 0;
                s.asked_turn = 0;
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

    #[test]
    fn same_owner_turns_prevent_stale_stop_from_killing_reload() {
        let t = Turns::default();
        // Load #1 commits on owner 10, turn 1.
        t.ask_turn(Some(10), Some(1));
        t.opened_turn(Some(10), Some(1));
        assert!(t.has_loaded());

        // Reload on same owner: stop(turn=2) + load(turn=3).
        // Case A: load(turn=3) wins the lock before stop(turn=2) arrives.
        t.ask_turn(Some(10), Some(3));
        t.opened_turn(Some(10), Some(3));
        assert!(!t.may_stop_turn(Some(10), Some(2)), "stale stop(turn=2) must not kill load(turn=3)");
        assert!(t.wanted_turn(Some(10), Some(3)));

        // Case B: stop(turn=4) runs BEFORE load(turn=5) commits Phase 1 (e.g. during stream probe).
        t.ask_turn(Some(10), Some(5));
        assert!(t.may_stop_turn(Some(10), Some(4)), "stop(turn=4) must stop older loaded turn=3");
        t.stopped_by_turn(Some(10), Some(4));
        assert!(!t.has_loaded());
        assert!(t.wanted_turn(Some(10), Some(5)), "stop(turn=4) must not cancel newer ask(turn=5)");

        // Case C: late ask(turn=4) arriving after stop(turn=4) is ignored.
        t.ask_turn(Some(10), Some(4));
        assert!(t.wanted_turn(Some(10), Some(5)));
        assert!(!t.wanted_turn(Some(10), Some(4)));
    }
}
