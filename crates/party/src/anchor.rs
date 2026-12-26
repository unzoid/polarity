//! Zero-heartbeat Watch-Party synchronization primitives:
//!
//! 1. [`TimelineAnchor`] — 48-byte binary LWW timeline tuple `(pos, wall_ms, rate, flags, epoch)`
//!    so participants compute `target_pos(t)` locally with **0 messages during steady-state playback**
//!    (allowing Cloudflare Durable Objects WebSocket Hibernation to sleep at $0 compute).
//! 2. [`NtpClock`] — RFC 5905 4-timestamp clock offset estimator with lowest-RTT Marzullo filtering
//!    (isolating asymmetric transit spikes and holding residual error to single-digit milliseconds).
//! 3. [`PllController`] — continuous micro-rate PI/PLL playback rate controller (`0.97x..=1.03x`),
//!    eliminating jarring hard seeks for drifts under 1.5s while converging smoothly.

pub const ANCHOR_WIRE_LEN: usize = 48;
pub const ANCHOR_VERSION: u8 = 1;

pub(crate) const MAX_POSITION: f64 = 7.0 * 86_400.0;
const SAMPLE_WINDOW_MS: f64 = 30_000.0;
const FLAG_PLAYING: u32 = 1 << 0;
const FLAG_BUFFERING_HOLD: u32 = 1 << 1;

/// Authoritative 48-byte LWW watch-party timeline anchor.
///
/// Little-endian wire layout (48 bytes total, shared verbatim with `edge/party-worker/src/protocol.ts`):
/// - `[0..4]`   `u32`: `(version << 24) | flags` (`bit 0 = playing`, `bit 1 = buffering_hold`)
/// - `[4..8]`   `f32`: nominal playback rate (e.g. `1.0`)
/// - `[8..16]`  `f64`: `anchor_pos_s` (media position in seconds at `anchor_wall_ms`)
/// - `[16..24]` `f64`: `anchor_wall_ms` (server UTC ms when anchor was minted)
/// - `[24..32]` `u64`: `epoch` (monotonic LWW revision; highest wins)
/// - `[32..40]` `u64`: `media_hash` (64-bit FNV-1a of `video_id`)
/// - `[40..48]` `u64`: `seq` (room event sequence)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineAnchor {
    pub playing: bool,
    pub buffering_hold: bool,
    pub rate: f32,
    pub anchor_pos_s: f64,
    pub anchor_wall_ms: f64,
    pub epoch: u64,
    pub media_hash: u64,
    pub seq: u64,
}

impl TimelineAnchor {
    /// Projects the expected media position (seconds) at `synced_wall_ms` with zero network chatter.
    pub fn target_pos_at(&self, synced_wall_ms: f64) -> f64 {
        if !self.playing || self.buffering_hold {
            return self.anchor_pos_s.max(0.0);
        }
        let elapsed_s = (synced_wall_ms - self.anchor_wall_ms) / 1000.0;
        let rate = f64::from(self.rate.clamp(0.25, 4.0));
        (self.anchor_pos_s + elapsed_s * rate).max(0.0)
    }

    /// Returns `true` if `candidate` supersedes `self` under LWW `(epoch, seq)` ordering.
    pub fn is_superseded_by(&self, candidate: &TimelineAnchor) -> bool {
        (candidate.epoch, candidate.seq) > (self.epoch, self.seq)
    }

    pub fn encode(&self) -> [u8; ANCHOR_WIRE_LEN] {
        let mut out = [0u8; ANCHOR_WIRE_LEN];
        let mut flags = u32::from(ANCHOR_VERSION) << 24;
        if self.playing {
            flags |= FLAG_PLAYING;
        }
        if self.buffering_hold {
            flags |= FLAG_BUFFERING_HOLD;
        }
        out[0..4].copy_from_slice(&flags.to_le_bytes());
        out[4..8].copy_from_slice(&self.rate.to_le_bytes());
        out[8..16].copy_from_slice(&self.anchor_pos_s.to_le_bytes());
        out[16..24].copy_from_slice(&self.anchor_wall_ms.to_le_bytes());
        out[24..32].copy_from_slice(&self.epoch.to_le_bytes());
        out[32..40].copy_from_slice(&self.media_hash.to_le_bytes());
        out[40..48].copy_from_slice(&self.seq.to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != ANCHOR_WIRE_LEN {
            return None;
        }
        let header = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
        let version = (header >> 24) as u8;
        if version != ANCHOR_VERSION {
            return None;
        }
        let rate = f32::from_le_bytes(bytes[4..8].try_into().ok()?);
        let anchor_pos_s = f64::from_le_bytes(bytes[8..16].try_into().ok()?);
        let anchor_wall_ms = f64::from_le_bytes(bytes[16..24].try_into().ok()?);
        if !(0.25..=4.0).contains(&rate) || !(0.0..=MAX_POSITION).contains(&anchor_pos_s) || !anchor_wall_ms.is_finite()
        {
            return None;
        }
        let epoch = u64::from_le_bytes(bytes[24..32].try_into().ok()?);
        let media_hash = u64::from_le_bytes(bytes[32..40].try_into().ok()?);
        let seq = u64::from_le_bytes(bytes[40..48].try_into().ok()?);
        Some(Self {
            playing: (header & FLAG_PLAYING) != 0,
            buffering_hold: (header & FLAG_BUFFERING_HOLD) != 0,
            rate,
            anchor_pos_s,
            anchor_wall_ms,
            epoch,
            media_hash,
            seq,
        })
    }
}

/// Deterministic 64-bit FNV-1a media hash matching `edge/party-worker/src/protocol.ts`.
pub fn media_id_hash(video_id: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in video_id.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[derive(Debug, Clone, Copy)]
struct NtpSample {
    received_ms: f64,
    offset_ms: f64,
    rtt_ms: f64,
}

/// RFC 5905 4-timestamp clock offset estimator with lowest-RTT Marzullo filtering.
#[derive(Debug, Clone)]
pub struct NtpClock {
    samples: Vec<NtpSample>,
    max_samples: usize,
    offset_ms: f64,
    min_rtt_ms: f64,
    step_streak: i8,
}

impl Default for NtpClock {
    fn default() -> Self {
        Self::new(8)
    }
}

impl NtpClock {
    pub fn new(max_samples: usize) -> Self {
        Self {
            samples: Vec::with_capacity(max_samples),
            max_samples: max_samples.max(1),
            offset_ms: 0.0,
            min_rtt_ms: 0.0,
            step_streak: 0,
        }
    }

    /// Records one 4-timestamp exchange (`t1`: client send, `t2`: server recv, `t3`: server send, `t4`: client recv).
    pub fn record(&mut self, t1_ms: f64, t2_ms: f64, t3_ms: f64, t4_ms: f64) {
        self.try_record(t1_ms, t2_ms, t3_ms, t4_ms);
    }

    pub fn is_synced(&self) -> bool {
        !self.samples.is_empty()
    }

    pub(crate) fn try_record(&mut self, t1_ms: f64, t2_ms: f64, t3_ms: f64, t4_ms: f64) -> bool {
        let rtt = (t4_ms - t1_ms) - (t3_ms - t2_ms);
        let offset = ((t2_ms - t1_ms) + (t3_ms - t4_ms)) * 0.5;
        if t4_ms < t1_ms || t3_ms < t2_ms || !(0.0..=10_000.0).contains(&rtt) || !offset.is_finite() {
            return false;
        }
        // A wall clock step invalidates even the best low-RTT samples.
        // Large steps (> max(0.6*rtt, 2s)) reset immediately; moderate steps (> max(0.6*rtt, 1s))
        // reset after two consecutive same-sign shifts so asymmetric spikes don't flush good samples.
        let delta = offset - self.offset_ms;
        if !self.samples.is_empty() && delta.abs() > (rtt * 0.6).max(2_000.0) {
            self.samples.clear();
            self.step_streak = 0;
        } else if !self.samples.is_empty() && delta.abs() > (rtt * 0.6).max(1_000.0) {
            let dir = if delta > 0.0 { 1 } else { -1 };
            if self.step_streak == dir {
                self.samples.clear();
                self.step_streak = 0;
            } else {
                self.step_streak = dir;
            }
        } else {
            self.step_streak = 0;
        }
        self.samples.retain(|s| (0.0..SAMPLE_WINDOW_MS).contains(&(t4_ms - s.received_ms)));
        if self.samples.len() == self.max_samples {
            self.samples.remove(0);
        }
        self.samples.push(NtpSample { received_ms: t4_ms, offset_ms: offset, rtt_ms: rtt });

        // Select the lowest-RTT half (minimum queuing delay -> minimum path asymmetry) and take their median offset.
        let mut sorted = self.samples.clone();
        sorted.sort_by(|a, b| a.rtt_ms.total_cmp(&b.rtt_ms));
        self.min_rtt_ms = sorted[0].rtt_ms;
        let keep = (sorted.len() / 2).max(1);
        let mut best_offsets: Vec<f64> = sorted[..keep].iter().map(|s| s.offset_ms).collect();
        best_offsets.sort_by(f64::total_cmp);
        let mid = best_offsets.len() / 2;
        self.offset_ms = if best_offsets.len() % 2 == 1 {
            best_offsets[mid]
        } else {
            best_offsets[mid - 1] * 0.5 + best_offsets[mid] * 0.5
        };
        true
    }

    pub fn offset_ms(&self) -> f64 {
        self.offset_ms
    }

    pub fn min_rtt_ms(&self) -> f64 {
        self.min_rtt_ms
    }

    pub fn synced_now_ms(&self, local_wall_ms: f64) -> f64 {
        local_wall_ms + self.offset_ms
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PllAction {
    /// Within deadband; keep nominal rate.
    Hold(f64),
    /// Smooth pitch-corrected micro-rate nudge within `[nominal * (1 - max_dev), nominal * (1 + max_dev)]`.
    SetRate(f64),
    /// Discontinuity exceeds hard-seek threshold; seek directly to target seconds and reset rate to nominal.
    Seek { target_pos_s: f64, nominal_rate: f64 },
}

/// Continuous PI/PLL follower controller (`0.97x..=1.03x` around nominal speed).
#[derive(Debug, Clone)]
pub struct PllController {
    pub deadband_s: f64,
    pub hard_seek_s: f64,
    pub max_rate_dev: f64,
    pub kp: f64,
    pub ki: f64,
    integral_s: f64,
    nudging: bool,
}

impl Default for PllController {
    fn default() -> Self {
        Self {
            deadband_s: 0.020,
            hard_seek_s: 1.500,
            max_rate_dev: 0.030,
            kp: 0.08,
            ki: 0.008,
            integral_s: 0.0,
            nudging: false,
        }
    }
}

impl PllController {
    pub fn reset(&mut self) {
        self.integral_s = 0.0;
        self.nudging = false;
    }

    /// Computes the next playback control action given `target_pos_s - actual_pos_s` (`dt_s` since last tick).
    pub fn step(&mut self, target_pos_s: f64, actual_pos_s: f64, nominal_rate: f64, dt_s: f64) -> PllAction {
        let nominal = if nominal_rate.is_finite() { nominal_rate.clamp(0.25, 4.0) } else { 1.0 };
        let err_s = target_pos_s - actual_pos_s;
        if !err_s.is_finite()
            || !dt_s.is_finite()
            || !nominal_rate.is_finite()
            || !self.kp.is_finite()
            || !self.ki.is_finite()
            || !(0.0..=1.0).contains(&self.max_rate_dev)
        {
            self.reset();
            return PllAction::Hold(nominal);
        }
        if err_s.abs() >= self.hard_seek_s {
            self.reset();
            return PllAction::Seek { target_pos_s: target_pos_s.max(0.0), nominal_rate: nominal };
        }
        if err_s.abs() <= self.deadband_s * if self.nudging { 1.0 } else { 1.5 } {
            self.nudging = false;
            // Gently bleed integrator inside deadband to prevent windup oscillation.
            self.integral_s *= 0.85;
            return PllAction::Hold(nominal);
        }
        self.nudging = true;
        let dt = dt_s.clamp(0.01, 2.0);
        self.integral_s = (self.integral_s + err_s * dt).clamp(-2.0, 2.0);
        let adjustment = (self.kp * err_s + self.ki * self.integral_s).clamp(-self.max_rate_dev, self.max_rate_dev);
        if adjustment.is_finite() {
            PllAction::SetRate(nominal * (1.0 + adjustment))
        } else {
            self.reset();
            PllAction::Hold(nominal)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_anchor_binary_roundtrip_and_projection() {
        let a = TimelineAnchor {
            playing: true,
            buffering_hold: false,
            rate: 1.0,
            anchor_pos_s: 123.456,
            anchor_wall_ms: 1_765_000_000_000.0,
            epoch: 7,
            media_hash: media_id_hash("tt0944947:1:1"),
            seq: 42,
        };
        let bytes = a.encode();
        assert_eq!(bytes.len(), ANCHOR_WIRE_LEN);
        assert_eq!(TimelineAnchor::decode(&bytes), Some(a));

        // 10 seconds later with 0 heartbeats: exact deterministic target.
        let pos = a.target_pos_at(a.anchor_wall_ms + 10_000.0);
        assert!((pos - 133.456).abs() < 1e-9);

        // Buffering hold freezes timeline cleanly.
        let held = TimelineAnchor { buffering_hold: true, ..a };
        assert!((held.target_pos_at(a.anchor_wall_ms + 30_000.0) - 123.456).abs() < 1e-9);

        // Reject invalid length and wrong version.
        assert_eq!(TimelineAnchor::decode(&bytes[..47]), None);
        let mut bad = bytes;
        bad[3] = 99;
        assert_eq!(TimelineAnchor::decode(&bad), None);
    }

    #[test]
    fn ntp_clock_filters_jitter_spikes_and_recovers_offset() {
        let true_offset = -870.0; // client clock is 870ms ahead of server
        let mut clk = NtpClock::default();
        // Mix of clean 140ms symmetric exchanges and asymmetric jitter spikes
        let exchanges = [
            (70.0, 70.0),
            (180.0, 70.0), // +110ms uplink spike
            (72.0, 71.0),
            (69.0, 70.0),
            (70.0, 220.0), // +150ms downlink spike
            (71.0, 70.0),
        ];
        let mut t = 10_000.0;
        for (up, down) in exchanges {
            let t1 = t;
            let t2 = t1 + true_offset + up;
            let t3 = t2 + 1.0;
            let t4 = t3 - true_offset + down;
            clk.record(t1, t2, t3, t4);
            t += 1_000.0;
        }
        assert!((clk.offset_ms() - true_offset).abs() < 2.0, "residual error too high: {}", clk.offset_ms());
    }

    #[test]
    fn pll_converges_smoothly_without_hard_seek_under_threshold() {
        let mut pll = PllController::default();
        let mut actual = 100.0;
        let mut target = 100.6; // 600ms behind
        let mut seeks = 0;
        for _ in 0..120 {
            match pll.step(target, actual, 1.0, 0.25) {
                PllAction::Seek { .. } => seeks += 1,
                PllAction::SetRate(r) => {
                    assert!((0.97..=1.03).contains(&r), "rate out of bounds: {r}");
                    actual += 0.25 * r;
                }
                PllAction::Hold(r) => actual += 0.25 * r,
            }
            target += 0.25;
        }
        assert_eq!(seeks, 0, "should converge via micro-rate without hard seeking");
        assert!((target - actual).abs() < 0.025, "did not converge: err={}", target - actual);

        // Discontinuity >= 1.5s triggers immediate Seek.
        assert!(
            matches!(pll.step(200.0, 100.0, 1.0, 0.25), PllAction::Seek { target_pos_s, .. } if (target_pos_s - 200.0).abs() < 1e-9)
        );
    }

    #[test]
    fn rejects_bad_exchanges_and_expires_minimum_rtt() {
        let mut clock = NtpClock::default();
        for (t1, t2, t3, t4) in
            [(1.0, 1.0, 1.0, 0.0), (0.0, 1.0, 5.0, 3.0), (0.0, 0.0, 0.0, 10_001.0), (0.0, 0.0, 0.0, f64::NAN)]
        {
            clock.record(t1, t2, t3, t4);
            assert!(!clock.is_synced());
        }
        clock.record(0.0, 50.0, 50.0, 100.0);
        assert!(clock.is_synced());
        clock.record(60_000.0, 61_500.0, 61_500.0, 61_000.0);
        assert_eq!((clock.min_rtt_ms(), clock.offset_ms()), (1000.0, 1000.0));
        clock.record(1000.0, 61_500.0, 61_500.0, 2000.0);
        assert_eq!(clock.offset_ms(), 60_000.0);
    }

    #[test]
    fn ntp_clock_resets_immediately_on_3s_step_and_after_two_consecutive_1_5s_steps() {
        let mut clk = NtpClock::default();
        let mut t = 10_000.0;
        for _ in 0..4 {
            clk.record(t, t + 50.0, t + 51.0, t + 101.0);
            t += 1_000.0;
        }
        assert!(clk.offset_ms().abs() < 2.0);

        // 3s forward local clock step -> offset shifts by -3000ms -> resets immediately on 1 sample.
        let t_step = t + 3_000.0;
        clk.record(t_step, t + 50.0, t + 51.0, t_step + 101.0);
        assert!((clk.offset_ms() - (-3_000.0)).abs() < 2.0, "3s step did not reset: {}", clk.offset_ms());

        // 1.5s further forward step -> 1st sample arms streak, 2nd consecutive same-sign sample resets.
        t += 1_000.0;
        let t_mod1 = t + 4_500.0;
        clk.record(t_mod1, t + 50.0, t + 51.0, t_mod1 + 101.0);
        t += 1_000.0;
        let t_mod2 = t + 4_500.0;
        clk.record(t_mod2, t + 50.0, t + 51.0, t_mod2 + 101.0);
        assert!((clk.offset_ms() - (-4_500.0)).abs() < 2.0, "1.5s 2-sample step did not reset: {}", clk.offset_ms());
    }

    #[test]
    fn pll_rejects_nonfinite_inputs_and_holds_around_threshold() {
        let mut pll = PllController::default();
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(pll.step(0.5, 0.0, 1.0, bad), PllAction::Hold(1.0));
            assert_eq!(pll.step(bad, 0.0, bad, 0.25), PllAction::Hold(1.0));
            assert_eq!(pll.integral_s, 0.0);
        }
        assert_eq!(pll.step(0.023, 0.0, 1.0, 0.25), PllAction::Hold(1.0));
        assert!(matches!(pll.step(0.031, 0.0, 1.0, 0.25), PllAction::SetRate(_)));
        assert!(matches!(pll.step(0.023, 0.0, 1.0, 0.25), PllAction::SetRate(_)));
        assert_eq!(pll.step(0.019, 0.0, 1.0, 0.25), PllAction::Hold(1.0));
    }
}
