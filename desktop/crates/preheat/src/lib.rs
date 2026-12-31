//! Says which card is likely to be opened next, early enough to load it first.
//!
//! [`Preheat`] takes the moves of the pointer and the cards on the screen, and gives back what to load and what to
//! cancel. It has no clock, no threads and no network of its own. A mouse at rest sends nothing, so nothing here waits
//! for time to pass but [`Preheat::focus_rests`], which the caller times.

#![forbid(unsafe_code)]

mod landing;
mod motion;
mod record;
mod schedule;
mod types;

pub use landing::Landing;
pub use record::{CardStatus, Forecast, ForecastCard, Tally};
pub use types::{Action, Conditions, Hold, Rect, Target, TargetId, Tier, Vec2};

use motion::Motion;
use record::Record;
use schedule::{Guess, Schedule};

/// How long the keyboard stays on a card before [`Preheat::focus_rests`] is due.
pub const FOCUS_REST: std::time::Duration = std::time::Duration::from_millis(150);

/// A hand at rest moves less than this.
const REACH_PX: f64 = 14.0;
/// Slower than this is no movement towards something.
const PEAK_PX_S: f64 = 150.0;
/// Before this a movement can still turn out to be a shake.
const AGE_S: f64 = 0.060;
/// Below this part of its highest speed, the pointer is about to stop. Above it, it passes over the cards under it.
const SLOWED: f64 = 0.6;
/// The cards go on for a while after the wheel stops.
const SCROLL_S: f64 = 0.300;

#[derive(Clone, Debug)]
pub struct Preheat {
    motion: Motion,
    landing: Option<Landing>,
    schedule: Schedule,
    record: Record,
    cards: Vec<Target>,
    shares: Vec<f64>,
    hold: Option<Hold>,
    scrolled_s: f64,
}

impl Default for Preheat {
    fn default() -> Self {
        Self::new()
    }
}

impl Preheat {
    pub fn new() -> Self {
        Self {
            motion: Motion::new(),
            landing: None,
            schedule: Schedule::new(),
            record: Record::default(),
            cards: Vec::new(),
            shares: Vec::new(),
            hold: None,
            scrolled_s: f64::NEG_INFINITY,
        }
    }

    pub fn pointer(
        &mut self,
        pos: Vec2,
        now_s: f64,
        cards: impl IntoIterator<Item = Target>,
        conditions: &Conditions,
    ) -> Vec<Action> {
        let mut out = Vec::new();
        if !self.motion.push(pos, now_s) {
            return out;
        }
        self.cards.clear();
        self.cards.extend(cards);
        self.landing = Landing::of(&self.motion);
        self.shares.clear();
        if let Some(landing) = &self.landing {
            self.shares.extend(self.cards.iter().map(|card| landing.share(card.bounds)));
        }
        self.hold = schedule::hold(conditions, now_s - self.scrolled_s < SCROLL_S, self.motion.is_shaking());
        let is_settling = self.motion.reach >= REACH_PX
            && self.motion.age_s() >= AGE_S
            && self.motion.peak >= PEAK_PX_S
            && self.motion.velocity.norm() <= SLOWED * self.motion.peak;
        let best = self
            .cards
            .iter()
            .zip(&self.shares)
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(card, share)| Guess { id: card.id, share: *share, is_settling })
            .filter(|_| self.motion.reach >= REACH_PX);
        let (cards, shares) = (&self.cards, &self.shares);
        let share = |id| cards.iter().position(|card| card.id == id).map_or(0.0, |at| shares[at]);
        self.schedule.step(best, share, self.hold, conditions, now_s, &mut out);
        self.note(&out);
        out
    }

    pub fn scrolled(&mut self, now_s: f64) {
        self.scrolled_s = now_s;
    }

    /// The pointer left the window.
    pub fn left(&mut self) -> Vec<Action> {
        let mut out = Vec::new();
        self.motion = Motion::new();
        self.landing = None;
        self.shares.clear();
        self.cards.clear();
        self.schedule.drop_all(&mut out);
        self.note(&out);
        out
    }

    /// The button went down on a card, about a tenth of a second before the click.
    pub fn pressed(&mut self, id: TargetId) -> Vec<Action> {
        let mut out = Vec::new();
        self.schedule.press(id, &mut out);
        self.note(&out);
        out
    }

    /// The keyboard or a pad went to a card. Call [`Self::focus_rests`] if it is still there after [`FOCUS_REST`].
    pub fn focused(&mut self, id: TargetId) -> Vec<Action> {
        let mut out = Vec::new();
        self.schedule.focus(id, &mut out);
        self.note(&out);
        out
    }

    pub fn focus_rests(&mut self, id: TargetId) -> Vec<Action> {
        let mut out = Vec::new();
        self.schedule.focus_rests(id, &mut out);
        self.note(&out);
        out
    }

    /// The caller could not start this load. It is asked again if the card is still the likeliest.
    pub fn declined(&mut self, id: TargetId, now_s: f64) {
        if !self.schedule.decline(id, now_s) {
            self.record.set(id, CardStatus::Idle);
        }
    }

    /// The load of a card came to its end, or there was nothing to load. A failed one is not tried again.
    pub fn ended(&mut self, id: TargetId, is_ready: bool) {
        self.schedule.end(id);
        self.record.set(id, if is_ready { CardStatus::Ready } else { CardStatus::Idle });
    }

    /// Whether the card is still a likely one.
    pub fn is_wanted(&self, id: TargetId) -> bool {
        self.schedule.tier(id).is_some()
    }

    /// The card was opened. `lead_ms` says how long before that its load began, if one did.
    pub fn opened(&mut self, id: TargetId, lead_ms: Option<u32>) {
        self.schedule.forget(id);
        self.record.click(id, lead_ms);
    }

    /// The card was loaded but not opened.
    pub fn wasted(&mut self, id: TargetId) {
        self.schedule.forget(id);
        self.record.wasted(id);
    }

    /// What the last move of the pointer led to, for drawing it.
    pub fn forecast(&self) -> Forecast {
        let mut cards: Vec<ForecastCard> = self
            .cards
            .iter()
            .zip(&self.shares)
            .map(|(card, share)| ForecastCard {
                bounds: card.bounds,
                share: *share,
                tier: self.schedule.tier(card.id),
                status: self.record.status(card.id),
            })
            .filter(|card| card.share >= 0.01 || card.tier.is_some())
            .collect();
        cards.sort_by(|a, b| b.share.total_cmp(&a.share));
        cards.truncate(8);
        Forecast {
            trail: self.motion.samples().collect(),
            landing: self.landing,
            cards,
            hold: self.hold,
            tally: self.record.tally.clone(),
        }
    }

    fn note(&mut self, actions: &[Action]) {
        for action in actions {
            match *action {
                Action::Start { id, tier } if tier >= Tier::Warm => self.record.set(id, CardStatus::Loading),
                Action::Cancel { id } => self.record.set(id, CardStatus::Idle),
                Action::Start { .. } => {}
            }
        }
    }
}
