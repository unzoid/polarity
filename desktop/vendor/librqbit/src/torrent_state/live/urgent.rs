//! Pieces the player is waiting for. They are shared block by block between all peers that can
//! deliver in time, instead of being handed whole to one peer.

use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

use librqbit_core::lengths::ValidPieceIndex;

use crate::type_aliases::PeerHandle;

const CHUNK: f64 = 16384.0;
/// A request this many seconds overdue is taken for lost.
const LOST: f64 = 1.5;
/// Nobody took a chunk of a piece for this many seconds: the forecast is wrong, whoever is free may.
const IDLE: f64 = 0.7;

/// One piece being fetched by many peers.
struct Shared {
    have: Vec<bool>,
    left: usize,
    /// Who was asked, and when each is expected to deliver.
    asked: Vec<Vec<(PeerHandle, Instant)>>,
    /// Neither here nor asked for.
    open: usize,
    /// Everything before this chunk is here or asked for.
    cursor: usize,
    /// When a chunk was last handed out or given back.
    touched: Instant,
}

/// A live peer: bytes per second, and when its queue will be empty.
#[derive(Clone, Copy)]
struct Pace {
    rate: f64,
    free: Instant,
    /// Last sign of life. A peer that stopped sending can't be counted on.
    seen: Instant,
}

#[derive(Default)]
pub(crate) struct Urgent {
    /// Missing pieces in playback order.
    order: Vec<ValidPieceIndex>,
    pieces: HashMap<ValidPieceIndex, Shared>,
    pace: HashMap<PeerHandle, Pace>,
    /// Which missing pieces each peer can deliver.
    has: HashMap<PeerHandle, Vec<ValidPieceIndex>>,
}

impl Urgent {
    pub fn contains(&self, p: ValidPieceIndex) -> bool {
        self.pieces.contains_key(&p)
    }
    pub fn pieces(&self) -> Vec<ValidPieceIndex> {
        self.pieces.keys().copied().collect()
    }
    pub fn insert(&mut self, p: ValidPieceIndex, have: Vec<bool>) {
        let left = have.iter().filter(|h| !**h).count();
        let asked = vec![Vec::new(); have.len()];
        self.pieces.insert(p, Shared { have, left, asked, open: left, cursor: 0, touched: Instant::now() });
    }
    pub fn set_order(&mut self, order: Vec<ValidPieceIndex>) {
        self.order = order;
    }
    pub fn set_has(&mut self, peer: PeerHandle, has: Vec<ValidPieceIndex>) {
        self.has.insert(peer, has);
    }
    pub fn set_pace(&mut self, peer: PeerHandle, rate: f64, busy: f64) {
        let seen = Instant::now();
        self.pace.insert(peer, Pace { rate, free: seen + Duration::from_secs_f64(busy), seen });
    }
    pub fn misses(&self, p: ValidPieceIndex, chunk: u32) -> bool {
        self.pieces.get(&p).is_some_and(|s| !s.have[chunk as usize])
    }
    /// A request for this chunk is already on the wire.
    pub fn note_asked(&mut self, p: ValidPieceIndex, chunk: u32, peer: PeerHandle) {
        let due = self.pace.get(&peer).map_or_else(|| Instant::now() + Duration::from_secs(1), |p| p.free);
        if let Some(s) = self.pieces.get_mut(&p)
            && let Some(a) = s.asked.get_mut(chunk as usize)
        {
            if a.is_empty() && !s.have[chunk as usize] {
                s.open -= 1;
            }
            a.push((peer, due));
        }
    }

    /// The next chunk `me` should fetch. `eta` is how long it needs to deliver one more, if known.
    pub fn pick(&mut self, me: PeerHandle, eta: Option<f64>, has: impl Fn(ValidPieceIndex) -> bool) -> Option<(ValidPieceIndex, u32)> {
        if self.order.is_empty() {
            return None;
        }
        let now = Instant::now();
        self.has.insert(me, self.order.iter().copied().filter(|p| has(*p)).collect());
        // When all peers that have the piece, each starting once its queue is empty, would have fetched `bytes`.
        let (pace, owners) = (&self.pace, &self.has);
        let done_at = |piece: ValidPieceIndex, bytes: f64| {
            let mut peers: Vec<(f64, f64)> = pace
                .iter()
                .filter(|(a, p)| (now - p.seen).as_secs_f64() < LOST && owners.get(*a).is_some_and(|h| h.contains(&piece)))
                .map(|(_, p)| (p.free.saturating_duration_since(now).as_secs_f64(), p.rate))
                .collect();
            peers.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut rate, mut credit) = (0.0, 0.0);
            for (i, (free, r)) in peers.iter().enumerate() {
                rate += r;
                credit += r * free;
                let t = (bytes + credit) / rate;
                if peers.get(i + 1).is_none_or(|n| t <= n.0) {
                    return t;
                }
            }
            f64::MAX
        };
        let due = now + Duration::from_secs_f64(eta.unwrap_or(1.0));
        let mut before = 0f64;
        for p in &self.order {
            let Some(s) = self.pieces.get_mut(p) else { continue };
            before += s.open as f64 * CHUNK;
            if s.left == 0 || !has(*p) {
                continue;
            }
            if s.open > 0 {
                // A peer that would deliver after the others are done only holds the piece up.
                if (now - s.touched).as_secs_f64() < IDLE && eta.is_some_and(|e| e > done_at(*p, before) + 0.05) {
                    continue;
                }
                while s.have[s.cursor] || !s.asked[s.cursor].is_empty() {
                    s.cursor += 1;
                }
                let c = s.cursor;
                s.asked[c].push((me, due));
                s.open -= 1;
                s.touched = now;
                return Some((*p, c as u32));
            }
            // All asked for: take over what this peer delivers clearly sooner.
            let Some(eta) = eta else { continue };
            let late = (0..s.have.len())
                .filter(|c| !s.have[*c] && s.asked[*c].iter().all(|a| a.0 != me))
                .filter(|c| s.asked[*c].iter().filter(|a| now.saturating_duration_since(a.1).as_secs_f64() < LOST).count() < 3)
                .filter_map(|c| s.asked[c].iter().map(|a| a.1).min().map(|t| (c, t)))
                .map(|(c, t)| {
                    // Overdue: nobody knows when it comes, so it gets later the longer it is late.
                    let wait = t.saturating_duration_since(now).as_secs_f64();
                    (c, if wait > 0.0 { wait } else { 3.0 * (now - t).as_secs_f64() })
                })
                .filter(|(_, wait)| *wait > eta * 1.3 + 0.1)
                .max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((c, _)) = late {
                s.asked[c].push((me, due));
                return Some((*p, c as u32));
            }
        }
        None
    }

    /// A chunk arrived. Returns the other peers still busy with it.
    pub fn got(&mut self, p: ValidPieceIndex, chunk: u32) -> Vec<PeerHandle> {
        let Some(s) = self.pieces.get_mut(&p) else { return vec![] };
        let c = chunk as usize;
        if !std::mem::replace(&mut s.have[c], true) {
            s.left -= 1;
            if s.asked[c].is_empty() {
                s.open -= 1;
            }
        }
        std::mem::take(&mut s.asked[c]).into_iter().map(|a| a.0).collect()
    }
    pub fn remove(&mut self, p: ValidPieceIndex) {
        self.pieces.remove(&p);
        self.order.retain(|o| *o != p);
    }
    pub fn forget_peer(&mut self, peer: PeerHandle) {
        self.pace.remove(&peer);
        self.has.remove(&peer);
        for s in self.pieces.values_mut() {
            let before = s.open;
            for a in &mut s.asked {
                a.retain(|x| x.0 != peer);
            }
            s.cursor = 0;
            s.open = (0..s.have.len()).filter(|c| !s.have[*c] && s.asked[*c].is_empty()).count();
            if s.open > before {
                s.touched = Instant::now();
            }
        }
    }
}

/// Measures one peer: how fast it sends and how long it takes to answer.
#[derive(Default)]
pub(crate) struct Meter {
    asked: HashMap<(u32, u32), Instant>,
    arrivals: VecDeque<(Instant, u32)>,
    rate: Option<f64>,
    answer: f64,
}

impl Meter {
    pub fn ask(&mut self, piece: u32, chunk: u32) {
        self.asked.insert((piece, chunk), Instant::now());
    }
    pub fn forget_requests(&mut self) {
        self.asked.clear();
    }
    pub fn rate(&self) -> Option<f64> {
        self.rate
    }
    pub fn got(&mut self, piece: u32, chunk: u32, len: u32) {
        let now = Instant::now();
        if let Some(t) = self.asked.remove(&(piece, chunk)) {
            let a = (now - t).as_secs_f64();
            self.answer = if self.answer == 0.0 { a } else { a.min(self.answer * 1.01) };
        }
        if self.arrivals.back().is_some_and(|b| (now - b.0).as_secs_f64() > 1.5) {
            self.arrivals.clear();
        }
        self.arrivals.push_back((now, len));
        while self.arrivals.front().is_some_and(|f| (now - f.0).as_secs_f64() > 2.0) {
            self.arrivals.pop_front();
        }
        let span = (now - self.arrivals[0].0).as_secs_f64();
        if self.arrivals.len() >= 4 && span > 0.02 {
            let bytes: u64 = self.arrivals.iter().skip(1).map(|a| a.1 as u64).sum();
            self.rate = Some(bytes as f64 / span);
        }
    }
    /// Requests to keep on the wire: enough to fill the round trip plus a short queue, so a jump drains fast.
    pub fn window(&self) -> usize {
        match self.rate {
            Some(r) => ((r * (self.answer + 0.4) / CHUNK) as usize).clamp(2, 400),
            None => 8,
        }
    }
    pub fn eta(&self, outstanding: usize) -> Option<f64> {
        Some(self.answer.min(1.0) + (outstanding + 1) as f64 * CHUNK / self.rate?)
    }
}
