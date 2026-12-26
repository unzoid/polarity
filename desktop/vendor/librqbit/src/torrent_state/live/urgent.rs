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

/// A second request is worthwhile only if it can beat every copy already on the wire.
/// A missed estimate grows less reliable with time, but a fresh estimate still counts.
fn rescue_delay(asked: &[(PeerHandle, Instant)], me: PeerHandle, now: Instant, eta: f64) -> Option<f64> {
    // Keep the jitter margin even for fast connections. A slow backup must halve the wait.
    let threshold = (2.0 * eta).max(1.3 * eta + 0.1);
    let mut active = 0;
    let mut earliest = f64::MAX;
    for &(peer, due) in asked {
        if peer == me {
            return None;
        }
        let overdue = now.saturating_duration_since(due).as_secs_f64();
        if overdue < LOST {
            active += 1;
            if active >= 3 {
                return None;
            }
        }
        let wait = if due > now { (due - now).as_secs_f64() } else { 3.0 * overdue };
        if wait <= threshold {
            return None;
        }
        earliest = earliest.min(wait);
    }
    (!asked.is_empty()).then_some(earliest)
}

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
        let mine = self.has.entry(me).or_default();
        mine.clear();
        mine.extend(self.order.iter().copied().filter(|p| has(*p)));
        // Only the capacity before our deadline matters. No need to allocate and sort
        // the peers by when their queues drain for every 16 KiB block.
        let (pace, owners) = (&self.pace, &self.has);
        let covered = |piece: ValidPieceIndex, mut bytes: f64, deadline: f64| {
            if deadline <= 0.0 {
                return false;
            }
            for (peer, p) in pace {
                let time = deadline - p.free.saturating_duration_since(now).as_secs_f64();
                if time > 0.0 && (now - p.seen).as_secs_f64() < LOST
                    && owners.get(peer).is_some_and(|h| h.contains(&piece))
                {
                    bytes -= time * p.rate;
                    if bytes < 0.0 {
                        return true;
                    }
                }
            }
            false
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
                if (now - s.touched).as_secs_f64() < IDLE && eta.is_some_and(|e| covered(*p, before, e - 0.05)) {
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
            let late = s.asked.iter().enumerate()
                .filter(|(c, _)| !s.have[*c])
                .filter_map(|(c, asked)| rescue_delay(asked, me, now, eta).map(|wait| (c, wait)))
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
    bytes: u64,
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
            self.bytes = 0;
        }
        self.arrivals.push_back((now, len));
        self.bytes += u64::from(len);
        while self.arrivals.front().is_some_and(|f| (now - f.0).as_secs_f64() > 2.0) {
            if let Some((_, expired)) = self.arrivals.pop_front() {
                self.bytes -= u64::from(expired);
            }
        }
        let span = (now - self.arrivals[0].0).as_secs_f64();
        if self.arrivals.len() >= 4 && span > 0.02 {
            // The interval begins when the first block has already arrived.
            let bytes = self.bytes - u64::from(self.arrivals[0].1);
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

#[cfg(test)]
mod tests {
    use super::*;
    use librqbit_core::lengths::Lengths;

    fn peer(port: u16) -> PeerHandle {
        ([127, 0, 0, 1], port).into()
    }

    #[test]
    fn an_overdue_copy_does_not_hide_a_timely_backup() {
        let now = Instant::now() + Duration::from_secs(2);
        let late = (peer(1), now - Duration::from_millis(400));
        let soon = (peer(2), now + Duration::from_millis(90));
        assert!(rescue_delay(&[late], peer(3), now, 0.05).is_some());
        assert!(rescue_delay(&[late, soon], peer(3), now, 0.05).is_none());
        assert!(rescue_delay(&[soon, late], peer(3), now, 0.05).is_none());
        assert!(rescue_delay(&[late, soon], peer(3), now + Duration::from_millis(300), 0.05).is_some());
    }

    #[test]
    fn backups_need_a_clear_lead_and_a_free_slot() {
        let now = Instant::now();
        let due = now + Duration::from_millis(450);
        let pending = [(peer(1), due), (peer(2), due), (peer(3), due)];
        assert!(rescue_delay(&pending[..1], peer(1), now, 0.01).is_none());
        assert!(rescue_delay(&pending[..1], peer(2), now, 0.25).is_none());
        assert!(rescue_delay(&pending[..2], peer(3), now, 0.1).is_some());
        assert!(rescue_delay(&pending, peer(4), now, 0.1).is_none());
    }

    #[test]
    fn only_peers_with_the_piece_can_cover_its_deadline() {
        let p = Lengths::new(16384, 16384).unwrap().validate_piece_index(0).unwrap();
        let mut u = Urgent::default();
        u.insert(p, vec![false]);
        u.set_order(vec![p]);
        u.set_pace(peer(1), CHUNK * 10.0, 0.05);
        u.set_has(peer(1), vec![p]);
        assert_eq!(u.pick(peer(2), Some(0.5), |_| true), None);
        u.set_has(peer(1), vec![]);
        assert_eq!(u.pick(peer(2), Some(0.5), |_| true), Some((p, 0)));
        assert_eq!(u.got(p, 0), vec![peer(2)]);
    }

    #[test]
    fn rolling_bytes_expire_and_reset_after_idle() {
        let mut m = Meter::default();
        let now = Instant::now();
        for (ms, size) in [(2400, 500), (1100, 200), (800, 300), (400, 400)] {
            m.arrivals.push_back((now - Duration::from_millis(ms), size));
            m.bytes += u64::from(size);
        }
        m.got(1, 0, 100);
        assert_eq!(m.bytes, 1000);
        let span = (m.arrivals.back().unwrap().0 - m.arrivals[0].0).as_secs_f64();
        assert_eq!(m.rate(), Some(800.0 / span));
        for (at, _) in &mut m.arrivals {
            *at -= Duration::from_secs(3);
        }
        m.got(1, 1, 1024);
        assert_eq!(m.bytes, 1024);
        assert_eq!(m.arrivals.len(), 1);
    }
}
