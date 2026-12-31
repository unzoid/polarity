//! What became of the loads, for the overlay.

use crate::landing::Landing;
use crate::types::{Hold, Rect, TargetId, Tier, Vec2};
use std::collections::VecDeque;

const KEPT: usize = 32;
const CLICKS: usize = 24;

/// What the overlay says about a card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CardStatus {
    #[default]
    Idle,
    Loading,
    Ready,
    /// It was opened. Its load had begun this many milliseconds before.
    Hit(u32),
    Wasted,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ForecastCard {
    pub bounds: Rect,
    pub share: f64,
    pub tier: Option<Tier>,
    pub status: CardStatus,
}

#[derive(Clone, Debug, Default)]
pub struct Tally {
    pub hits: u32,
    pub misses: u32,
    pub wasted: u32,
    pub last_lead_ms: u32,
    /// The head start of the last clicks, oldest first. A miss is 0.
    pub leads_ms: VecDeque<u32>,
}

/// All that the overlay draws.
#[derive(Clone, Debug, Default)]
pub struct Forecast {
    pub trail: Vec<Vec2>,
    pub landing: Option<Landing>,
    /// The likeliest first.
    pub cards: Vec<ForecastCard>,
    pub hold: Option<Hold>,
    pub tally: Tally,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Record {
    pub tally: Tally,
    statuses: VecDeque<(TargetId, CardStatus)>,
}

impl Record {
    pub fn set(&mut self, id: TargetId, status: CardStatus) {
        self.statuses.retain(|(own, _)| *own != id);
        self.statuses.push_back((id, status));
        if self.statuses.len() > KEPT {
            self.statuses.pop_front();
        }
    }

    pub fn status(&self, id: TargetId) -> CardStatus {
        self.statuses.iter().find(|(own, _)| *own == id).map_or(CardStatus::Idle, |(_, status)| *status)
    }

    pub fn click(&mut self, id: TargetId, lead_ms: Option<u32>) {
        match lead_ms {
            Some(lead_ms) => {
                self.tally.hits += 1;
                self.set(id, CardStatus::Hit(lead_ms));
            }
            None => self.tally.misses += 1,
        }
        self.tally.last_lead_ms = lead_ms.unwrap_or(0);
        self.tally.leads_ms.push_back(self.tally.last_lead_ms);
        if self.tally.leads_ms.len() > CLICKS {
            self.tally.leads_ms.pop_front();
        }
    }

    pub fn wasted(&mut self, id: TargetId) {
        self.tally.wasted += 1;
        self.set(id, CardStatus::Wasted);
    }
}
