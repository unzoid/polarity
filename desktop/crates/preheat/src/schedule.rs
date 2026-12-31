//! Which cards are loaded ahead, from the first guess to the press.

use crate::types::{Action, Conditions, Hold, TargetId, Tier};

const MOST: usize = 8;
/// The share of the landing a card needs for each tier.
const LOCAL_AT: f64 = 0.30;
const WARM_AT: f64 = 0.60;
const FULL_AT: f64 = 0.80;
/// A load goes on until its card has almost no share left. Most movements come back to it before that.
const DROP_AT: f64 = 0.07;
const AT_ONCE: usize = 2;
/// More pictures in view than this still loading, and nothing is loaded ahead.
const VISIBLE_LOADING: usize = 2;
/// How long the app keeps a load it could not start.
const RETRY_S: f64 = 0.100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Pointer,
    Focus,
    Press,
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    id: TargetId,
    tier: Tier,
    /// What it had before `tier`, to go back to if that cannot start.
    before: Option<Tier>,
    by: By,
    is_loading: bool,
}

/// The card with the largest share.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Guess {
    pub id: TargetId,
    pub share: f64,
    /// The pointer is about to stop.
    pub is_settling: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Schedule {
    slots: Vec<Slot>,
    retry_s: f64,
}

impl Schedule {
    pub fn new() -> Self {
        Self { slots: Vec::with_capacity(MOST), retry_s: f64::NEG_INFINITY }
    }

    pub fn tier(&self, id: TargetId) -> Option<Tier> {
        self.slots.iter().find(|slot| slot.id == id).map(|slot| slot.tier)
    }

    pub fn forget(&mut self, id: TargetId) {
        self.slots.retain(|slot| slot.id != id);
    }

    /// Whether anything of an earlier load is left.
    pub fn decline(&mut self, id: TargetId, now_s: f64) -> bool {
        self.retry_s = now_s + RETRY_S;
        self.slots.retain_mut(|slot| {
            if slot.id == id {
                let Some(before) = slot.before.take() else { return false };
                slot.tier = before;
            }
            true
        });
        self.tier(id).is_some_and(|tier| tier >= Tier::Warm)
    }

    pub fn end(&mut self, id: TargetId) {
        for slot in self.slots.iter_mut().filter(|slot| slot.id == id) {
            slot.is_loading = false;
        }
    }

    /// Lets go of the slots that `goes` picks, and cancels what of it still loads.
    fn drop_where(&mut self, out: &mut Vec<Action>, goes: impl Fn(&Slot) -> bool) {
        self.slots.retain(|slot| {
            let goes = goes(slot);
            if goes && slot.is_loading {
                out.push(Action::Cancel { id: slot.id });
            }
            !goes
        });
    }

    pub fn drop_all(&mut self, out: &mut Vec<Action>) {
        self.drop_where(out, |slot| slot.by != By::Press);
    }

    fn start(&mut self, id: TargetId, tier: Tier, by: By, out: &mut Vec<Action>) {
        let before = self.tier(id);
        self.forget(id);
        if self.slots.len() == MOST {
            self.slots.remove(0);
        }
        self.slots.push(Slot { id, tier, before, by, is_loading: tier >= Tier::Warm });
        out.push(Action::Start { id, tier });
    }

    /// A press is no guess, so nothing holds it back. It also starts what an earlier load had to leave out.
    pub fn press(&mut self, id: TargetId, out: &mut Vec<Action>) {
        self.drop_where(out, |slot| slot.by == By::Press && slot.id != id);
        self.start(id, Tier::Full, By::Press, out);
    }

    /// The keyboard came to a card. It may go on at once, so only what is on this device is read.
    pub fn focus(&mut self, id: TargetId, out: &mut Vec<Action>) {
        self.drop_where(out, |slot| slot.by == By::Focus && slot.id != id);
        if self.tier(id).is_none() {
            self.start(id, Tier::Local, By::Focus, out);
        }
    }

    /// The keyboard stayed on a card.
    pub fn focus_rests(&mut self, id: TargetId, out: &mut Vec<Action>) {
        if self.tier(id).is_none_or(|tier| tier < Tier::Warm) {
            self.start(id, Tier::Warm, By::Focus, out);
        }
    }

    pub fn step(
        &mut self,
        best: Option<Guess>,
        share: impl Fn(TargetId) -> f64,
        hold: Option<Hold>,
        conditions: &Conditions,
        now_s: f64,
        out: &mut Vec<Action>,
    ) {
        if hold.is_some_and(Hold::stops_loads) {
            self.drop_all(out);
            return;
        }
        self.drop_where(out, |slot| slot.by == By::Pointer && share(slot.id) < DROP_AT);
        let Some(Guess { id, share: part, is_settling }) = best.filter(|_| hold.is_none() && now_s >= self.retry_s)
        else {
            return;
        };
        let (warm_at, at_once) = if conditions.saves_power { (FULL_AT, 1) } else { (WARM_AT, AT_ONCE) };
        let has_room = self.slots.iter().filter(|slot| slot.id != id && slot.is_loading).count() < at_once;
        let can_decode = !conditions.saves_power && !conditions.is_memory_full && conditions.decoder_headroom > 1;
        let tier = if is_settling && has_room && part >= FULL_AT && can_decode {
            Tier::Full
        } else if is_settling && has_room && part >= warm_at {
            Tier::Warm
        } else if part >= LOCAL_AT {
            Tier::Local
        } else {
            return;
        };
        if self.tier(id).is_none_or(|before| tier > before) {
            self.start(id, tier, By::Pointer, out);
        }
    }
}

pub(crate) fn hold(conditions: &Conditions, is_scrolling: bool, is_shaking: bool) -> Option<Hold> {
    [
        (conditions.is_resizing, Hold::Resizing),
        (conditions.is_covered, Hold::Covered),
        (!conditions.is_focused, Hold::Unfocused),
        (conditions.is_dragging, Hold::Dragging),
        (is_scrolling, Hold::Scrolling),
        (is_shaking, Hold::Shaking),
        (conditions.has_slow_frames, Hold::SlowFrames),
        (conditions.is_rate_limited, Hold::RateLimited),
        (conditions.visible_loading > VISIBLE_LOADING, Hold::Loading),
    ]
    .into_iter()
    .find_map(|(holds, why)| holds.then_some(why))
}
