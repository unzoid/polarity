//! Slot 2 — 7-Regime Continuous-Time HMM, scroll kinematics & `entered_by_scroll` taint,
//! violent shake/erratic-motion suppression gate, and gamepad focus cadence gate.
//!
//! Per #44 fix #1, this module supplies ONLY:
//! 1. Regime prior log-odds `log(pi_0(r_t) / (1 - pi_0(r_t)))` for Slot 3's null logit;
//! 2. Hard quiescent / scroll / shake / host-flag fast-path suppression gates.

use crate::config::{
    InputFrame, PreheatConfig, REGIME_COUNT, Regime, ScrollInput, SuppressReason, Target, TargetId, Vec2,
};
use crate::filter::KinematicState;

/// Fixed capacity for tracking `entered_by_scroll` tainted card IDs (zero heap alloc).
const TAINT_CAP: usize = 16;

/// Per-regime null hypothesis prior `P(H_0 | r)` from Master Spec #45.
const P_NULL_GIVEN_REGIME: [f64; REGIME_COUNT] = [
    0.99,  // Idle
    0.995, // ScrollRiding
    0.98,  // ChromeExit
    0.90,  // ReadingTracer
    0.80,  // ExploratoryScan
    0.22,  // BallisticApproach
    0.05,  // TerminalHoming
];

/// Continuous-time transition target distribution matrix rows `P_target[from][to]`.
/// Enforces `ScrollRiding (1) !-> TerminalHoming (6)` directly!
const TRANSITION_TARGET: [[f64; REGIME_COUNT]; REGIME_COUNT] = [
    // From Idle (0):
    [0.60, 0.06, 0.05, 0.07, 0.12, 0.09, 0.01],
    // From ScrollRiding (1): ZERO direct jump to TerminalHoming (6)!
    [0.25, 0.45, 0.04, 0.08, 0.12, 0.06, 0.00],
    // From ChromeExit (2):
    [0.25, 0.05, 0.40, 0.05, 0.15, 0.09, 0.01],
    // From ReadingTracer (3):
    [0.18, 0.08, 0.04, 0.42, 0.15, 0.10, 0.03],
    // From ExploratoryScan (4):
    [0.12, 0.06, 0.06, 0.10, 0.36, 0.24, 0.06],
    // From BallisticApproach (5):
    [0.05, 0.03, 0.06, 0.04, 0.12, 0.36, 0.34],
    // From TerminalHoming (6):
    [0.22, 0.03, 0.04, 0.05, 0.08, 0.08, 0.50],
];

/// Continuous-time relaxation rate `lambda_row` (1/s) out of each regime.
const TRANSITION_RATE: [f64; REGIME_COUNT] = [1.8, 3.0, 2.5, 2.0, 3.2, 4.5, 3.5];

#[derive(Clone, Copy, Debug, Default)]
struct TaintEntry {
    id: TargetId,
    tainted_at_s: f64,
    anchor_pos: Vec2,
    active: bool,
}

/// Output of Slot 2 for the current step.
#[derive(Clone, Copy, Debug)]
pub struct RegimeOutput {
    pub belief: [f64; REGIME_COUNT],
    pub regime: Regime,
    /// Regime-derived null prior `P(H_0 | r_{1:t})`.
    pub p_null_prior: f64,
    /// True if quiescent/host-gated fast-path should short-circuit K-card scoring.
    pub fast_path_quiescent: bool,
    /// Hard suppression reason blocking new speculative preheats (overlay may still score on Shake).
    pub suppress: Option<SuppressReason>,
    /// True if pointer is currently pointing toward top chrome bar / right scrollbar / window exit.
    pub chrome_ray: bool,
}

/// 7-Regime Continuous-Time HMM + scroll taint + shake gate + gamepad cadence tracker.
#[derive(Clone, Debug)]
pub struct RegimeTracker {
    belief: [f64; REGIME_COUNT],
    last_scroll_s: f64,
    scroll_isi_ema_s: f64,
    scroll_cooldown_s: f64,
    last_scroll_vel: f64,
    shake_tripped: bool,
    shake_clean_since_s: Option<f64>,
    taints: [TaintEntry; TAINT_CAP],
    // Gamepad / keyboard focus cadence gate (#31 / #44).
    last_focus_s: f64,
    last_focus_dt_s: f64,
    focus_fast_until_s: f64,
}

impl Default for RegimeTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl RegimeTracker {
    pub fn new() -> Self {
        let mut belief = [0.0; REGIME_COUNT];
        belief[Regime::Idle.index()] = 1.0;
        Self {
            belief,
            last_scroll_s: f64::NEG_INFINITY,
            scroll_isi_ema_s: 0.16,
            scroll_cooldown_s: 0.24,
            last_scroll_vel: 0.0,
            shake_tripped: false,
            shake_clean_since_s: None,
            taints: [TaintEntry::default(); TAINT_CAP],
            last_focus_s: f64::NEG_INFINITY,
            last_focus_dt_s: 1.0,
            focus_fast_until_s: f64::NEG_INFINITY,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Record a scroll impulse, adapting post-scroll cooldown in `[0.20, 0.38]` s.
    pub fn on_scroll(&mut self, scroll: ScrollInput, pointer_pos: Vec2, targets: &[Target]) {
        let isi = (scroll.now_s - self.last_scroll_s).max(0.0);
        if isi > 0.005 && isi < 1.5 {
            self.scroll_isi_ema_s = 0.7 * self.scroll_isi_ema_s + 0.3 * isi;
        }
        self.scroll_cooldown_s = (1.5 * self.scroll_isi_ema_s).clamp(0.20, 0.38);
        self.last_scroll_s = scroll.now_s;
        let imp_vel = (scroll.delta_x.hypot(scroll.delta_y) * 60.0).max(scroll.scroll_velocity_px_s.abs());
        self.last_scroll_vel = imp_vel;

        // Immediately shift belief into ScrollRiding.
        self.belief = [0.02, 0.94, 0.01, 0.01, 0.01, 0.01, 0.00];

        // Taint any card currently under the cursor or newly revealed.
        for t in targets {
            if t.newly_revealed || t.bounds.contains(pointer_pos) {
                self.mark_tainted(t.id, scroll.now_s, pointer_pos);
            }
        }
    }

    /// Notify mouse exit -> force Idle/ChromeExit belief.
    pub fn on_mouse_exit(&mut self) {
        self.belief = [0.65, 0.0, 0.35, 0.0, 0.0, 0.0, 0.0];
        self.shake_tripped = false;
        self.shake_clean_since_s = None;
    }

    /// Evaluate gamepad/keyboard focus cadence (#31 / #44: NEVER rely on `is_held`).
    /// Returns `true` if stepping too rapidly (`dt_focus < 200 ms`) and should hold at T0.
    pub fn on_focus_step(&mut self, now_s: f64) -> bool {
        let dt = now_s - self.last_focus_s;
        self.last_focus_dt_s = dt;
        self.last_focus_s = now_s;
        if dt < 0.200 {
            self.focus_fast_until_s = now_s + 0.140;
            true
        } else {
            now_s < self.focus_fast_until_s
        }
    }

    /// Returns whether a target is currently tainted by `entered_by_scroll`.
    pub fn is_tainted(&self, id: TargetId, pos: Vec2, now_s: f64) -> bool {
        for entry in &self.taints {
            if entry.active && entry.id == id {
                // Taint clears after screen-space motion > 16 px post-cooldown or > 450 ms post-cooldown.
                let dt_since_scroll = now_s - self.last_scroll_s;
                let moved = pos.dist(entry.anchor_pos);
                let after_cool = dt_since_scroll > self.scroll_cooldown_s;
                let cleared_by_move = after_cool && moved > 16.0;
                let cleared_by_settle = dt_since_scroll > self.scroll_cooldown_s + 0.450;
                if !cleared_by_move && !cleared_by_settle {
                    return true;
                }
            }
        }
        false
    }

    /// Record a card as tainted by scroll.
    pub fn mark_tainted(&mut self, id: TargetId, now_s: f64, pos: Vec2) {
        let mut oldest_idx = 0usize;
        let mut oldest_t = f64::INFINITY;
        for (i, slot) in self.taints.iter_mut().enumerate() {
            if slot.active && slot.id == id {
                slot.tainted_at_s = now_s;
                slot.anchor_pos = pos;
                return;
            }
            if !slot.active {
                *slot = TaintEntry { id, tainted_at_s: now_s, anchor_pos: pos, active: true };
                return;
            }
            if slot.tainted_at_s < oldest_t {
                oldest_t = slot.tainted_at_s;
                oldest_idx = i;
            }
        }
        self.taints[oldest_idx] = TaintEntry { id, tainted_at_s: now_s, anchor_pos: pos, active: true };
    }

    /// Prune expired taints and taint newly entered cards during active scroll.
    fn update_taints(&mut self, kin: &KinematicState, frame: &InputFrame, targets: &[Target]) {
        let dt_scroll = kin.now_s - self.last_scroll_s;
        let scroll_active = frame.scroll_velocity_px_s.abs() > 20.0 || dt_scroll < self.scroll_cooldown_s;

        if scroll_active {
            for t in targets {
                if t.newly_revealed || (t.bounds.contains(kin.pos) && kin.stroke_path_len < 12.0) {
                    self.mark_tainted(t.id, kin.now_s, kin.pos);
                }
            }
        }

        for entry in &mut self.taints {
            if !entry.active {
                continue;
            }
            let after_cool = dt_scroll > self.scroll_cooldown_s;
            let moved = kin.pos.dist(entry.anchor_pos);
            if (after_cool && moved > 16.0) || dt_scroll > self.scroll_cooldown_s + 0.450 {
                entry.active = false;
            }
        }
    }

    /// Detect whether cursor is in or heading straight toward window chrome / scrollbar / viewport exit.
    fn detect_chrome_ray(kin: &KinematicState, frame: &InputFrame, cfg: &PreheatConfig) -> bool {
        let w = frame.viewport_w.max(100.0);
        let h = frame.viewport_h.max(100.0);
        if kin.pos.y < cfg.chrome_top_px || kin.pos.x > w - cfg.chrome_right_px {
            return true;
        }
        if kin.speed < 120.0 {
            return false;
        }
        // Check 180 ms linear ray hitting top chrome bar, right scrollbar, or leaving viewport.
        let proj = kin.pos + kin.vel.scale(0.18);
        proj.y < cfg.chrome_top_px * 0.75
            || proj.x > w - cfg.chrome_right_px * 0.5
            || proj.x < -10.0
            || proj.y > h + 10.0
    }

    /// Step the 7-regime continuous-time HMM and suppression gates.
    pub fn update(
        &mut self,
        kin: &KinematicState,
        frame: &InputFrame,
        targets: &[Target],
        cfg: &PreheatConfig,
    ) -> RegimeOutput {
        self.update_taints(kin, frame, targets);

        let dt = kin.dt_s.clamp(0.0, 1.0);
        let dt_scroll = (kin.now_s - self.last_scroll_s).max(0.0);
        let v_scroll = frame.scroll_velocity_px_s.abs().max(if dt_scroll < 0.08 { self.last_scroll_vel } else { 0.0 });
        let chrome_ray = Self::detect_chrome_ray(kin, frame, cfg);

        // Update shake / erratic-motion suppression gate (#37 46s shake test, #58/#64):
        // Reset on >150 ms stroke pause so prior shakes never poison a new reach, and require n_flip >= 1
        // so smooth 0-flip curved avoidance arcs never false-trip.
        if kin.stroke_reset {
            self.shake_tripped = false;
            self.shake_clean_since_s = None;
        }
        let shake_condition = (kin.n_flip >= 2 && kin.speed > 260.0)
            || (kin.n_flip >= 1 && kin.w_sigma_theta > 1.05 && kin.speed > 350.0);
        if shake_condition {
            self.shake_tripped = true;
            self.shake_clean_since_s = None;
        } else if self.shake_tripped {
            let clean = kin.n_flip <= 1 && kin.w_sigma_theta < 0.45;
            if clean {
                let since = *self.shake_clean_since_s.get_or_insert(kin.now_s);
                if kin.now_s - since >= 0.120 {
                    self.shake_tripped = false;
                    self.shake_clean_since_s = None;
                }
            } else {
                self.shake_clean_since_s = None;
            }
        }

        // 1. Irregular-dt continuous-time prediction step:
        //    pi_{t|t-1} = sum_i pi_{t-1}[i] * (e^{-lambda_i dt} e_i + (1 - e^{-lambda_i dt}) P_target[i])
        let mut pred = [0.0f64; REGIME_COUNT];
        for i in 0..REGIME_COUNT {
            let pi = self.belief[i];
            if pi <= 0.0 {
                continue;
            }
            let stay = (-TRANSITION_RATE[i] * dt).exp();
            let leave = 1.0 - stay;
            pred[i] += pi * stay;
            for j in 0..REGIME_COUNT {
                pred[j] += pi * leave * TRANSITION_TARGET[i][j];
            }
        }
        // Any -> Idle when still > 0.9 s; any -> ScrollRiding on active scroll velocity.
        if kin.dt_still_s > 0.9 {
            for p in &mut pred {
                *p *= 0.15;
            }
            pred[Regime::Idle.index()] += 0.85;
        }
        if v_scroll > 20.0 {
            for p in &mut pred {
                *p *= 0.10;
            }
            pred[Regime::ScrollRiding.index()] += 0.90;
        }

        // 2. Normalized 9-feature diagonal Gaussian/Bernoulli emission log-likelihoods (#55 fix #1).
        // EVERY state scores the EXACT SAME 9 features so normalization constants `-ln(sigma)` balance across all 7 states!
        let v = kin.speed;
        let a_par = kin.a_parallel;
        let rho_str = kin.rho_straight;
        let ax_dom = kin.horiz_axis_ratio;
        let flips = kin.n_flip as f64;
        let still = kin.dt_still_s;

        let mut log_post = [0.0f64; REGIME_COUNT];
        let mut max_lp = f64::NEG_INFINITY;
        let scroll_recent = (-dt_scroll / 0.25).exp();
        let chrome_f = if chrome_ray { 1.0 } else { 0.0 };

        for r in 0..REGIME_COUNT {
            let prior = pred[r].max(1e-9).ln();
            let ll = match r {
                // Idle: very low speed, low accel, high still time, zero flips, no scroll.
                // Penalize Idle during post-arrival verification dwell after a real reach (#58 fix #1).
                0 => {
                    let dwell_pen = if kin.reach_disp >= 24.0 && still < 0.35 { -4.5 } else { 0.0 };
                    gauss_ll(v, 5.0, 35.0)
                        + gauss_ll(a_par, 0.0, 220.0)
                        + gauss_ll(rho_str, 0.50, 0.45)
                        + gauss_ll(ax_dom, 0.50, 0.35)
                        + gauss_ll(flips, 0.0, 0.80)
                        + gauss_ll(still, 0.70, 0.45)
                        + gauss_ll(v_scroll, 0.0, 45.0)
                        + bern_ll(scroll_recent, 0.05)
                        + bern_ll(chrome_f, 0.15)
                        + dwell_pen
                }
                // ScrollRiding: high scroll velocity or recent scroll impulse.
                1 => {
                    gauss_ll(v, 60.0, 260.0)
                        + gauss_ll(a_par, 0.0, 500.0)
                        + gauss_ll(rho_str, 0.50, 0.45)
                        + gauss_ll(ax_dom, 0.50, 0.35)
                        + gauss_ll(flips, 0.5, 1.50)
                        + gauss_ll(still, 0.20, 0.45)
                        + gauss_ll(v_scroll, 320.0, 200.0)
                        + bern_ll(scroll_recent, 0.92)
                        + bern_ll(chrome_f, 0.15)
                }
                // ChromeExit: chrome_ray strongly active, moderate-to-high straight speed.
                2 => {
                    gauss_ll(v, 550.0, 420.0)
                        + gauss_ll(a_par, 100.0, 750.0)
                        + gauss_ll(rho_str, 0.88, 0.22)
                        + gauss_ll(ax_dom, 0.50, 0.35)
                        + gauss_ll(flips, 0.2, 1.00)
                        + gauss_ll(still, 0.02, 0.25)
                        + gauss_ll(v_scroll, 0.0, 45.0)
                        + bern_ll(scroll_recent, 0.05)
                        + bern_ll(chrome_f, 0.95)
                }
                // ReadingTracer: steady horizontal shelf scan at 120–440 px/s, high ax_dom & straightness (#58 fix #2).
                3 => {
                    gauss_ll(v, 250.0, 165.0)
                        + gauss_ll(a_par, 0.0, 220.0)
                        + gauss_ll(rho_str, 0.90, 0.14)
                        + gauss_ll(ax_dom, 0.92, 0.09)
                        + gauss_ll(flips, 0.2, 1.00)
                        + gauss_ll(still, 0.05, 0.25)
                        + gauss_ll(v_scroll, 0.0, 45.0)
                        + bern_ll(scroll_recent, 0.08)
                        + bern_ll(chrome_f, 0.08)
                }
                // ExploratoryScan: moderate speed, meandering / lower straightness, more flips.
                4 => {
                    gauss_ll(v, 380.0, 280.0)
                        + gauss_ll(a_par, 0.0, 650.0)
                        + gauss_ll(rho_str, 0.52, 0.26)
                        + gauss_ll(ax_dom, 0.50, 0.32)
                        + gauss_ll(flips, 2.2, 1.40)
                        + gauss_ll(still, 0.02, 0.22)
                        + gauss_ll(v_scroll, 0.0, 45.0)
                        + bern_ll(scroll_recent, 0.10)
                        + bern_ll(chrome_f, 0.12)
                }
                // BallisticApproach: high speed, straight path, launching/cruising, few flips.
                5 => {
                    gauss_ll(v, 820.0, 460.0)
                        + gauss_ll(a_par, 350.0, 950.0)
                        + gauss_ll(rho_str, 0.92, 0.16)
                        + gauss_ll(ax_dom, 0.55, 0.35)
                        + gauss_ll(flips, 0.0, 0.75)
                        + gauss_ll(still, 0.0, 0.18)
                        + gauss_ll(v_scroll, 0.0, 45.0)
                        + bern_ll(scroll_recent, 0.05)
                        + bern_ll(chrome_f, 0.04)
                }
                // TerminalHoming: covers both terminal braking and post-arrival verification dwell (#58 fix #1).
                _ => {
                    let clutch_pen = if kin.is_clutch_pause { -6.0 } else { 0.0 };
                    let scroll_pen = if dt_scroll < self.scroll_cooldown_s { -8.0 } else { 0.0 };
                    let (v_mu, v_sig, a_mu, a_sig) = if kin.reach_disp >= 24.0 {
                        (110.0, 145.0, -450.0, 680.0)
                    } else {
                        (200.0, 175.0, -950.0, 780.0)
                    };
                    gauss_ll(v, v_mu, v_sig)
                        + gauss_ll(a_par, a_mu, a_sig)
                        + gauss_ll(rho_str, 0.85, 0.22)
                        + gauss_ll(ax_dom, 0.55, 0.35)
                        + gauss_ll(flips, 0.4, 0.90)
                        + gauss_ll(still, 0.06, 0.20)
                        + gauss_ll(v_scroll, 0.0, 45.0)
                        + bern_ll(scroll_recent, 0.03)
                        + bern_ll(chrome_f, 0.04)
                        + clutch_pen
                        + scroll_pen
                }
            };
            let lp = prior + ll;
            log_post[r] = lp;
            if lp > max_lp {
                max_lp = lp;
            }
        }

        // Normalize posterior belief.
        let mut sum = 0.0;
        for lp in &mut log_post {
            *lp = (*lp - max_lp).exp();
            sum += *lp;
        }
        if sum > 0.0 && sum.is_finite() {
            for i in 0..REGIME_COUNT {
                self.belief[i] = log_post[i] / sum;
            }
        }

        // Dominant regime and regime null prior.
        let mut best_idx = 0usize;
        let mut best_p = -1.0;
        let mut p_null_prior = 0.0;
        for i in 0..REGIME_COUNT {
            if self.belief[i] > best_p {
                best_p = self.belief[i];
                best_idx = i;
            }
            p_null_prior += P_NULL_GIVEN_REGIME[i] * self.belief[i];
        }
        let quiescent_mass = self.belief[Regime::Idle.index()]
            + self.belief[Regime::ScrollRiding.index()]
            + self.belief[Regime::ChromeExit.index()];

        // Hard host & safety suppression gates.
        let host_suppress = if frame.is_resizing {
            Some(SuppressReason::Resizing)
        } else if frame.is_occluded {
            Some(SuppressReason::Occluded)
        } else if !frame.is_focused {
            Some(SuppressReason::Unfocused)
        } else if frame.button_held {
            Some(SuppressReason::ButtonHeld)
        } else if v_scroll > 20.0 || dt_scroll < self.scroll_cooldown_s {
            Some(SuppressReason::ScrollCooldown)
        } else {
            None
        };

        // #58 fix #1: parked tremor gated unconditionally on `reach_disp < 14.0` (kills velocity-spike tremor FPs),
        // and quiescent fast-path gated on `dt_still_s > 0.40 || reach_disp < 14.0` so post-arrival dwell never self-cancels!
        let parked_tremor = kin.reach_disp < 14.0;
        let regime = if parked_tremor && host_suppress.is_none() { Regime::Idle } else { Regime::ALL[best_idx] };
        let fast_path_quiescent = host_suppress.is_some()
            || parked_tremor
            || (cfg.flags.use_regime_hmm
                && quiescent_mass > 0.85
                && kin.speed < 25.0
                && (kin.dt_still_s > 0.40 || kin.reach_disp < 14.0));

        let suppress = if let Some(reason) = host_suppress {
            Some(reason)
        } else if self.shake_tripped {
            Some(SuppressReason::ShakeErratic)
        } else if fast_path_quiescent {
            Some(SuppressReason::Quiescent)
        } else {
            None
        };

        RegimeOutput {
            belief: self.belief,
            regime,
            p_null_prior: p_null_prior.clamp(0.01, 0.999),
            fast_path_quiescent,
            suppress,
            chrome_ray,
        }
    }
}

#[inline]
fn gauss_ll(x: f64, mu: f64, sigma: f64) -> f64 {
    let z = (x - mu) / sigma;
    -0.5 * z * z - sigma.ln()
}

#[inline]
fn bern_ll(obs_prob: f64, p: f64) -> f64 {
    let q = obs_prob.clamp(0.0, 1.0);
    let pc = p.clamp(1e-4, 1.0 - 1e-4);
    q * pc.ln() + (1.0 - q) * (1.0 - pc).ln()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Rect;

    #[test]
    fn scroll_taint_blocks_until_post_cooldown_pointer_motion() {
        let cfg = PreheatConfig::default();
        let mut rt = RegimeTracker::new();
        let card = Target { id: 7, bounds: Rect::new(100.0, 100.0, 285.0, 160.0), ..Default::default() };
        let pos = Vec2::new(200.0, 180.0);
        rt.on_scroll(
            ScrollInput {
                now_s: 1.0,
                delta_x: 0.0,
                delta_y: 80.0,
                is_precise: true,
                scroll_velocity_px_s: 250.0,
                ..Default::default()
            },
            pos,
            &[card],
        );
        assert!(rt.is_tainted(7, pos, 1.05));
        // Still tainted during cooldown even if slightly nudged.
        assert!(rt.is_tainted(7, Vec2::new(205.0, 180.0), 1.10));
        // Clears after cooldown + > 16 px intentional movement.
        assert!(!rt.is_tainted(7, Vec2::new(225.0, 180.0), 1.40));
        // Also suppresses during scroll cooldown.
        let kin = KinematicState { now_s: 1.05, dt_s: 0.016, pos, ..Default::default() };
        let out = rt.update(&kin, &InputFrame { now_s: 1.05, ..Default::default() }, &[card], &cfg);
        assert_eq!(out.suppress, Some(SuppressReason::ScrollCooldown));
    }

    #[test]
    fn shake_gate_trips_and_recovers_with_hysteresis() {
        let cfg = PreheatConfig::default();
        let mut rt = RegimeTracker::new();
        let frame = InputFrame { now_s: 2.0, ..Default::default() };
        let shake_kin = KinematicState {
            now_s: 2.0,
            dt_s: 0.016,
            pos: Vec2::new(400.0, 400.0),
            speed: 600.0,
            n_flip: 4,
            w_sigma_theta: 1.2,
            reach_disp: 65.0,
            ..Default::default()
        };
        let out = rt.update(&shake_kin, &frame, &[], &cfg);
        assert_eq!(out.suppress, Some(SuppressReason::ShakeErratic));

        // 50 ms of smooth motion is NOT enough to clear (needs 120 ms).
        let smooth1 = KinematicState {
            now_s: 2.05,
            dt_s: 0.05,
            pos: Vec2::new(430.0, 400.0),
            speed: 500.0,
            n_flip: 0,
            w_sigma_theta: 0.1,
            reach_disp: 95.0,
            ..Default::default()
        };
        let out1 = rt.update(&smooth1, &InputFrame { now_s: 2.05, ..frame }, &[], &cfg);
        assert_eq!(out1.suppress, Some(SuppressReason::ShakeErratic));

        // After 130 ms of smooth motion, gate clears.
        let smooth2 = KinematicState {
            now_s: 2.18,
            dt_s: 0.13,
            pos: Vec2::new(500.0, 400.0),
            speed: 500.0,
            n_flip: 0,
            w_sigma_theta: 0.1,
            reach_disp: 165.0,
            ..Default::default()
        };
        let out2 = rt.update(&smooth2, &InputFrame { now_s: 2.18, ..frame }, &[], &cfg);
        assert_ne!(out2.suppress, Some(SuppressReason::ShakeErratic));
    }

    #[test]
    fn gamepad_rapid_focus_cadence_gated() {
        let mut rt = RegimeTracker::new();
        assert!(!rt.on_focus_step(1.00));
        // 80 ms repeat step (< 200 ms) -> gated!
        assert!(rt.on_focus_step(1.08));
        assert!(rt.on_focus_step(1.16));
        // Settles > 200 ms later -> unlocked!
        assert!(!rt.on_focus_step(1.50));
    }
}
