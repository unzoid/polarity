//! Slot 1 — Stage 0 micro-burst coalescer, Morrison dimensionless fading-memory quadratic filter
//! (with stroke-onset anchor subtraction), mouse/trackpad device fingerprinting, and Frenet/equi-affine
//! differential geometry.

use crate::config::{DeviceClass, PreheatConfig, ScrollInput, Vec2, sigmoid};

/// Ring-buffer capacity for recent direction-flip hysteresis & angular deviation (~350ms window).
const FLIP_RING_CAP: usize = 32;
/// Ring-buffer capacity for visual trail export (stack-allocated, zero heap).
pub const TRAIL_CAP: usize = 16;

/// Filtered kinematic & geometric snapshot produced at every pointer sample.
#[derive(Clone, Copy, Debug)]
pub struct KinematicState {
    pub now_s: f64,
    pub dt_s: f64,
    pub pos: Vec2,
    pub vel: Vec2,
    pub acc: Vec2,
    pub speed: f64,
    pub speed_peak_stroke: f64,
    pub a_parallel: f64,
    pub a_perp: f64,
    pub kappa: f64,
    pub omega: f64,
    /// Braking purity in `[0, 1]`.
    pub rho_brake: f64,
    /// Two-thirds power-law equi-affine gain `K(t) = v * max(|kappa|, 1e-4)^(1/3)`.
    pub equi_affine_k: f64,
    /// Collapse ratio `gamma_K = K(t) / K_stroke_peak`.
    pub gamma_k: f64,
    /// Noise-gated direction flips (`>= 8 px` hysteresis) in the last 350 ms.
    pub n_flip: u32,
    /// Path straightness `||p_t - p_0|| / L_path` in `[0, 1]`.
    pub rho_straight: f64,
    /// Horizontal dominance `|dx| / (|dx| + |dy| + eps)` over stroke.
    pub horiz_axis_ratio: f64,
    /// Recency-weighted circular angular deviation in `[0, pi]` radians.
    pub w_sigma_theta: f64,
    /// Time elapsed since last meaningful displacement (`>= 1.5 px`).
    pub dt_still_s: f64,
    /// Current stroke onset timestamp.
    pub stroke_onset_s: f64,
    /// Current stroke onset position.
    pub stroke_onset_pos: Vec2,
    /// Total path length accumulated in current stroke.
    pub stroke_path_len: f64,
    /// Net Euclidean displacement `||pos - stroke_onset_pos||` in current stroke.
    pub stroke_disp: f64,
    /// Max displacement from initial stroke onset since last `> 150 ms` pause (NOT wiped by inflections).
    pub reach_disp: f64,
    /// Inferred pointing device class.
    pub device: DeviceClass,
    /// Trackpad posterior probability `P_tp = sigmoid(L_tp)`.
    pub p_trackpad: f64,
    /// True if the latest pause-and-resume matched a trackpad mid-transit clutch lift-off.
    pub is_clutch_pause: bool,
    /// True when the current event triggered a stroke reset (pause > 150ms or first sample).
    pub stroke_reset: bool,
    /// True when a clean curvature inflection or coherent re-aim (`> 20 deg`) occurred.
    pub inflection_triggered: bool,
    /// True when the sample was coalesced (`dt < 0.5 ms`) and did not advance the filter origin.
    pub coalesced: bool,
    /// Signed stroke curvature EMA (used for wrist-arc stability check).
    pub mean_kappa_stroke: f64,
}

impl Default for KinematicState {
    fn default() -> Self {
        Self {
            now_s: 0.0,
            dt_s: 0.0,
            pos: Vec2::ZERO,
            vel: Vec2::ZERO,
            acc: Vec2::ZERO,
            speed: 0.0,
            speed_peak_stroke: 0.0,
            a_parallel: 0.0,
            a_perp: 0.0,
            kappa: 0.0,
            omega: 0.0,
            rho_brake: 0.0,
            equi_affine_k: 0.0,
            gamma_k: 1.0,
            n_flip: 0,
            rho_straight: 1.0,
            horiz_axis_ratio: 0.5,
            w_sigma_theta: 0.0,
            dt_still_s: 0.0,
            stroke_onset_s: 0.0,
            stroke_onset_pos: Vec2::ZERO,
            stroke_path_len: 0.0,
            stroke_disp: 0.0,
            reach_disp: 0.0,
            device: DeviceClass::Mouse,
            p_trackpad: 0.5,
            is_clutch_pause: false,
            stroke_reset: false,
            inflection_triggered: false,
            coalesced: false,
            mean_kappa_stroke: 0.0,
        }
    }
}

/// Dimensionless Morrison fading-memory quadratic filter anchored at stroke onset (#44 fix).
#[derive(Clone, Copy, Debug)]
pub struct MorrisonFilter {
    /// Stroke-onset spatial anchor subtracted before accumulating `Y_0..Y_2` to prevent cancellation.
    anchor: Vec2,
    /// Shared time-moment scalars `S_0..S_4`.
    s: [f64; 5],
    /// Anchored coordinate moments `Y_0..Y_2` for X and Y.
    yx: [f64; 3],
    yy: [f64; 3],
    initialized: bool,
}

impl Default for MorrisonFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl MorrisonFilter {
    pub const fn new() -> Self {
        Self { anchor: Vec2::ZERO, s: [0.0; 5], yx: [0.0; 3], yy: [0.0; 3], initialized: false }
    }

    pub fn reset(&mut self, anchor: Vec2) {
        self.anchor = anchor;
        self.s = [1.0, 0.0, 0.0, 0.0, 0.0];
        self.yx = [0.0; 3];
        self.yy = [0.0; 3];
        self.initialized = true;
    }

    /// Update the filter and return `(hat_pos, v_quad, v_lin, hat_acc)` where `v_lin` is the
    /// non-ringing 2x2 linear fit velocity (used to suppress 3rd-order Gibbs bounce on hard stops).
    pub fn update_with_linear(&mut self, pos: Vec2, dt_s: f64, tau_f: f64) -> (Vec2, Vec2, Vec2, Vec2) {
        if !self.initialized {
            self.reset(pos);
            return (pos, Vec2::ZERO, Vec2::ZERO, Vec2::ZERO);
        }
        let tau = tau_f.max(1e-4);
        let dt = dt_s.max(0.0);
        let u = -dt / tau;
        let lam = u.exp();

        // Shift polynomial basis by u: S'_m = lam * sum_{r=0}^m C(m, r) u^{m-r} S_r + delta_{m,0}
        let u2 = u * u;
        let u3 = u2 * u;
        let u4 = u2 * u2;
        let s = self.s;
        self.s[0] = lam * s[0] + 1.0;
        self.s[1] = lam * (u * s[0] + s[1]);
        self.s[2] = lam * (u2 * s[0] + 2.0 * u * s[1] + s[2]);
        self.s[3] = lam * (u3 * s[0] + 3.0 * u2 * s[1] + 3.0 * u * s[2] + s[3]);
        self.s[4] = lam * (u4 * s[0] + 4.0 * u3 * s[1] + 6.0 * u2 * s[2] + 4.0 * u * s[3] + s[4]);

        let dx = pos.x - self.anchor.x;
        let dy = pos.y - self.anchor.y;
        let yx = self.yx;
        let yy = self.yy;
        self.yx[0] = lam * yx[0] + dx;
        self.yx[1] = lam * (u * yx[0] + yx[1]);
        self.yx[2] = lam * (u2 * yx[0] + 2.0 * u * yx[1] + yx[2]);
        self.yy[0] = lam * yy[0] + dy;
        self.yy[1] = lam * (u * yy[0] + yy[1]);
        self.yy[2] = lam * (u2 * yy[0] + 2.0 * u * yy[1] + yy[2]);

        let (bx, by) = self.solve_poly();
        let (lx, ly) = self.solve_linear();
        let inv_tau = 1.0 / tau;
        let inv_tau2 = inv_tau * inv_tau;
        let hat_pos = Vec2::new(self.anchor.x + bx[0], self.anchor.y + by[0]);
        let v_quad = Vec2::new(bx[1] * inv_tau, by[1] * inv_tau);
        let v_lin = Vec2::new(lx[1] * inv_tau, ly[1] * inv_tau);
        let hat_acc = Vec2::new(2.0 * bx[2] * inv_tau2, 2.0 * by[2] * inv_tau2);
        (hat_pos, v_quad, v_lin, hat_acc)
    }

    /// Update the filter with logical position `pos`, elapsed `dt_s > 0`, and time constant `tau_f > 0`.
    /// Returns `(hat_pos, hat_vel, hat_acc)`.
    pub fn update(&mut self, pos: Vec2, dt_s: f64, tau_f: f64) -> (Vec2, Vec2, Vec2) {
        let (p, v, _, a) = self.update_with_linear(pos, dt_s, tau_f);
        (p, v, a)
    }

    /// Non-ringing 2x2 linear fading-memory fit `[b0, b1]` per axis.
    fn solve_linear(&self) -> ([f64; 2], [f64; 2]) {
        let s0 = self.s[0];
        let s1 = self.s[1];
        let s2 = self.s[2];
        let det2 = s0 * s2 - s1 * s1;
        if det2 > 1e-9 && det2.is_finite() {
            let inv = 1.0 / det2;
            let bx = [(s2 * self.yx[0] - s1 * self.yx[1]) * inv, (-s1 * self.yx[0] + s0 * self.yx[1]) * inv];
            let by = [(s2 * self.yy[0] - s1 * self.yy[1]) * inv, (-s1 * self.yy[0] + s0 * self.yy[1]) * inv];
            return (bx, by);
        }
        let inv0 = if s0 > 1e-12 { 1.0 / s0 } else { 1.0 };
        ([self.yx[0] * inv0, 0.0], [self.yy[0] * inv0, 0.0])
    }

    /// Overwrite the latest point inside a micro-burst (`dt < 0.5 ms`) without advancing time.
    pub fn overwrite_latest(&mut self, prev_pos: Vec2, new_pos: Vec2) {
        if !self.initialized {
            self.reset(new_pos);
            return;
        }
        self.yx[0] += new_pos.x - prev_pos.x;
        self.yy[0] += new_pos.y - prev_pos.y;
    }

    /// Solve symmetric 3x3 normal equations `M b = Y` (`M_{ij} = S_{i+j}` with ridge `1e-3` on `M_22`),
    /// falling back to a 2x2 linear fit (`b_2 = 0`) when `S_0 < 3.5` or `det(M) < 1e-4`.
    fn solve_poly(&self) -> ([f64; 3], [f64; 3]) {
        let s0 = self.s[0];
        let s1 = self.s[1];
        let s2 = self.s[2];
        let s3 = self.s[3];
        let s4 = self.s[4] + 1e-3; // Ridge on M_22 for numeric conditioning.

        if s0 >= 3.5 {
            // Symmetric 3x3 determinant via cofactors.
            let c00 = s2 * s4 - s3 * s3;
            let c01 = -(s1 * s4 - s2 * s3);
            let c02 = s1 * s3 - s2 * s2;
            let det = s0 * c00 + s1 * c01 + s2 * c02;
            if det > 1e-4 && det.is_finite() {
                let c11 = s0 * s4 - s2 * s2;
                let c12 = -(s0 * s3 - s1 * s2);
                let c22 = s0 * s2 - s1 * s1;
                let inv_det = 1.0 / det;
                let bx = [
                    (c00 * self.yx[0] + c01 * self.yx[1] + c02 * self.yx[2]) * inv_det,
                    (c01 * self.yx[0] + c11 * self.yx[1] + c12 * self.yx[2]) * inv_det,
                    (c02 * self.yx[0] + c12 * self.yx[1] + c22 * self.yx[2]) * inv_det,
                ];
                let by = [
                    (c00 * self.yy[0] + c01 * self.yy[1] + c02 * self.yy[2]) * inv_det,
                    (c01 * self.yy[0] + c11 * self.yy[1] + c12 * self.yy[2]) * inv_det,
                    (c02 * self.yy[0] + c12 * self.yy[1] + c22 * self.yy[2]) * inv_det,
                ];
                return (bx, by);
            }
        }

        // 2x2 linear fallback with zero acceleration.
        let det2 = s0 * s2 - s1 * s1;
        if det2 > 1e-9 && det2.is_finite() {
            let inv = 1.0 / det2;
            let bx = [(s2 * self.yx[0] - s1 * self.yx[1]) * inv, (-s1 * self.yx[0] + s0 * self.yx[1]) * inv, 0.0];
            let by = [(s2 * self.yy[0] - s1 * self.yy[1]) * inv, (-s1 * self.yy[0] + s0 * self.yy[1]) * inv, 0.0];
            return (bx, by);
        }

        // Single-sample fallback.
        let inv0 = if s0 > 1e-12 { 1.0 / s0 } else { 1.0 };
        ([self.yx[0] * inv0, 0.0, 0.0], [self.yy[0] * inv0, 0.0, 0.0])
    }
}

/// Complete Slot 1 kinematic filter + device fingerprinter + geometric invariant tracker.
#[derive(Clone, Debug)]
pub struct PointerFilter {
    morrison: MorrisonFilter,
    has_sample: bool,
    last_raw_pos: Vec2,
    still_anchor: Vec2,
    last_time_s: f64,
    last_motion_time_s: f64,
    /// Fast 2-stage continuous-time velocity envelope (`tau = 7 ms`) — polling-rate invariant,
    /// cancels Nyquist sensor jitter, and suppresses Morrison 3x3 Gibbs step-stop bounce (#62).
    p_fast: Vec2,
    v_fast_ema: Vec2,

    // Stroke-level invariants.
    stroke_onset_s: f64,
    stroke_onset_pos: Vec2,
    reach_onset_pos: Vec2,
    reach_max_disp: f64,
    stroke_path_len: f64,
    stroke_abs_dx: f64,
    stroke_abs_dy: f64,
    speed_peak_stroke: f64,
    k_peak_stroke: f64,
    mean_kappa_stroke: f64,
    prev_kappa: f64,
    prev_kappa_sign: i8,
    prev_heading: Vec2,
    had_prev_heading: bool,

    // Clutch detection memory across stroke resets.
    pre_pause_heading: Vec2,
    pre_pause_speed: f64,
    pre_pause_braking: bool,
    pause_duration_s: f64,
    clutch_pending: bool,
    clutch_active_until_s: f64,

    // Online mouse vs trackpad log-odds in [-6, 6].
    l_tp: f64,
    subpixel_ema: f64,

    // Noise-gated direction-flip hysteresis (>= 8 px per axis) in 350 ms window.
    flip_anchor_x: f64,
    flip_anchor_y: f64,
    flip_dir_x: i8,
    flip_dir_y: i8,
    flip_times: [f64; FLIP_RING_CAP],
    flip_head: usize,
    flip_len: usize,

    // Recency-weighted circular resultant for angular deviation w_sigma_theta.
    circ_cos: f64,
    circ_sin: f64,
    circ_w: f64,

    // Recent cursor trail ring buffer for visual forecast export (zero alloc).
    trail: [Vec2; TRAIL_CAP],
    trail_head: usize,
    trail_len: usize,

    state: KinematicState,
}

impl Default for PointerFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl PointerFilter {
    pub fn new() -> Self {
        Self {
            morrison: MorrisonFilter::new(),
            has_sample: false,
            last_raw_pos: Vec2::ZERO,
            still_anchor: Vec2::ZERO,
            last_time_s: 0.0,
            last_motion_time_s: 0.0,
            p_fast: Vec2::ZERO,
            v_fast_ema: Vec2::ZERO,
            stroke_onset_s: 0.0,
            stroke_onset_pos: Vec2::ZERO,
            reach_onset_pos: Vec2::ZERO,
            reach_max_disp: 0.0,
            stroke_path_len: 0.0,
            stroke_abs_dx: 0.0,
            stroke_abs_dy: 0.0,
            speed_peak_stroke: 0.0,
            k_peak_stroke: 0.0,
            mean_kappa_stroke: 0.0,
            prev_kappa: 0.0,
            prev_kappa_sign: 0,
            prev_heading: Vec2::ZERO,
            had_prev_heading: false,
            pre_pause_heading: Vec2::ZERO,
            pre_pause_speed: 0.0,
            pre_pause_braking: false,
            pause_duration_s: 0.0,
            clutch_pending: false,
            clutch_active_until_s: f64::NEG_INFINITY,
            l_tp: -0.5, // Slight mouse prior; shifts rapidly on first scroll/subpixel cue.
            subpixel_ema: 0.0,
            flip_anchor_x: 0.0,
            flip_anchor_y: 0.0,
            flip_dir_x: 0,
            flip_dir_y: 0,
            flip_times: [f64::NEG_INFINITY; FLIP_RING_CAP],
            flip_head: 0,
            flip_len: 0,
            circ_cos: 0.0,
            circ_sin: 0.0,
            circ_w: 0.0,
            trail: [Vec2::ZERO; TRAIL_CAP],
            trail_head: 0,
            trail_len: 0,
            state: KinematicState::default(),
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    #[inline]
    pub fn state(&self) -> &KinematicState {
        &self.state
    }

    #[inline]
    pub fn device(&self) -> DeviceClass {
        if self.l_tp >= 0.0 { DeviceClass::Trackpad } else { DeviceClass::Mouse }
    }

    #[inline]
    pub fn p_trackpad(&self) -> f64 {
        sigmoid(self.l_tp)
    }

    /// Update mouse vs trackpad fingerprint from a scroll event.
    pub fn ingest_scroll(&mut self, scroll: ScrollInput) {
        if scroll.is_precise || scroll.is_touch {
            self.l_tp = (self.l_tp + 3.0).clamp(-6.0, 6.0);
        } else {
            self.l_tp = (self.l_tp - 2.5).clamp(-6.0, 6.0);
        }
        self.state.p_trackpad = self.p_trackpad();
        self.state.device = self.device();
    }

    /// Force a stroke re-anchor (e.g., on mouse exit or external changepoint).
    pub fn force_stroke_reset(&mut self, pos: Vec2, now_s: f64) {
        self.morrison.reset(pos);
        self.still_anchor = pos;
        self.p_fast = pos;
        self.v_fast_ema = Vec2::ZERO;
        self.stroke_onset_s = now_s;
        self.stroke_onset_pos = pos;
        self.reach_onset_pos = pos;
        self.reach_max_disp = 0.0;
        self.stroke_path_len = 0.0;
        self.stroke_abs_dx = 0.0;
        self.stroke_abs_dy = 0.0;
        self.speed_peak_stroke = 0.0;
        self.k_peak_stroke = 0.0;
        self.mean_kappa_stroke = 0.0;
        self.prev_kappa = 0.0;
        self.prev_kappa_sign = 0;
        self.had_prev_heading = false;
        self.flip_anchor_x = pos.x;
        self.flip_anchor_y = pos.y;
        self.flip_dir_x = 0;
        self.flip_dir_y = 0;
        self.flip_len = 0;
        self.flip_head = 0;
        self.circ_cos = 0.0;
        self.circ_sin = 0.0;
        self.circ_w = 0.0;
    }

    /// Copy the ordered recent cursor trail (oldest -> newest) into `out` and return length.
    pub fn copy_trail(&self, out: &mut [Vec2; TRAIL_CAP]) -> usize {
        let len = self.trail_len;
        let start = if len < TRAIL_CAP { 0 } else { self.trail_head };
        for (i, slot) in out.iter_mut().take(len).enumerate() {
            *slot = self.trail[(start + i) % TRAIL_CAP];
        }
        len
    }

    fn push_trail(&mut self, p: Vec2) {
        self.trail[self.trail_head] = p;
        self.trail_head = (self.trail_head + 1) % TRAIL_CAP;
        if self.trail_len < TRAIL_CAP {
            self.trail_len += 1;
        }
    }

    fn push_flip(&mut self, now_s: f64) {
        self.flip_times[self.flip_head] = now_s;
        self.flip_head = (self.flip_head + 1) % FLIP_RING_CAP;
        if self.flip_len < FLIP_RING_CAP {
            self.flip_len += 1;
        }
    }

    fn count_recent_flips(&self, now_s: f64, window_s: f64) -> u32 {
        let cutoff = now_s - window_s;
        let mut count = 0u32;
        for &ft in self.flip_times.iter().take(self.flip_len) {
            if ft >= cutoff {
                count += 1;
            }
        }
        count
    }

    /// Process a raw pointer sample `(pos, now_s)` and return the updated `KinematicState`.
    pub fn ingest(&mut self, pos: Vec2, now_s: f64, cfg: &PreheatConfig) -> KinematicState {
        if !pos.is_finite() || !now_s.is_finite() {
            return self.state;
        }

        // First sample initialization.
        if !self.has_sample {
            self.has_sample = true;
            self.last_raw_pos = pos;
            self.still_anchor = pos;
            self.last_time_s = now_s;
            self.last_motion_time_s = now_s;
            self.force_stroke_reset(pos, now_s);
            self.push_trail(pos);
            self.state = KinematicState {
                now_s,
                dt_s: 0.0,
                pos,
                stroke_onset_s: now_s,
                stroke_onset_pos: pos,
                device: self.device(),
                p_trackpad: self.p_trackpad(),
                stroke_reset: true,
                ..KinematicState::default()
            };
            return self.state;
        }

        let dt = now_s - self.last_time_s;
        // Guard non-monotonic clock or micro-burst coalescing (< 0.5 ms).
        if dt < cfg.coalesce_dt_s {
            if dt >= 0.0 {
                self.morrison.overwrite_latest(self.last_raw_pos, pos);
                self.last_raw_pos = pos;
                self.state.pos = pos;
                self.state.now_s = now_s;
            }
            self.state.coalesced = true;
            self.state.stroke_reset = false;
            self.state.inflection_triggered = false;
            return self.state;
        }

        // Sub-pixel coordinate fraction cue for trackpad vs mouse fingerprinting.
        let fx = (pos.x - pos.x.round()).abs();
        let fy = (pos.y - pos.y.round()).abs();
        let has_subpixel = if fx > 1e-3 || fy > 1e-3 { 1.0 } else { 0.0 };
        self.subpixel_ema = 0.92 * self.subpixel_ema + 0.08 * has_subpixel;
        if self.subpixel_ema > 0.4 {
            self.l_tp = (self.l_tp + 0.04).clamp(-6.0, 6.0);
        } else {
            self.l_tp = (self.l_tp - 0.02).clamp(-6.0, 6.0);
        }

        let raw_delta = pos - self.last_raw_pos;
        let step_dist = raw_delta.norm();
        // #55 fix #2: only reset still timer when net displacement from still_anchor >= 6 px
        // so 10 Hz physiological tremor (2.5 px amp / 5 px p2p) never defeats Idle/Quiescent gating.
        if (pos - self.still_anchor).norm() >= 6.0 {
            self.last_motion_time_s = now_s;
            self.still_anchor = pos;
        }

        // Check stroke reset on pause > 150 ms.
        if dt > cfg.stroke_reset_dt_s {
            // Save pre-pause heading & speed for trackpad clutch detection.
            if self.state.speed > 1.0 {
                self.pre_pause_heading = self.state.vel.scale(1.0 / self.state.speed);
                self.pre_pause_speed = self.state.speed;
                self.pre_pause_braking = self.state.a_parallel < -250.0;
                self.pause_duration_s = dt;
                self.clutch_pending =
                    (0.120..=0.380).contains(&dt) && self.pre_pause_speed > 450.0 && !self.pre_pause_braking;
            } else {
                self.clutch_pending = false;
            }
            self.force_stroke_reset(pos, now_s);
            self.last_raw_pos = pos;
            self.last_time_s = now_s;
            self.push_trail(pos);
            self.state = KinematicState {
                now_s,
                dt_s: dt,
                pos,
                vel: Vec2::ZERO,
                acc: Vec2::ZERO,
                speed: 0.0,
                speed_peak_stroke: 0.0,
                a_parallel: 0.0,
                a_perp: 0.0,
                kappa: 0.0,
                omega: 0.0,
                rho_brake: 0.0,
                equi_affine_k: 0.0,
                gamma_k: 1.0,
                n_flip: self.count_recent_flips(now_s, 0.350),
                rho_straight: 1.0,
                horiz_axis_ratio: 0.5,
                w_sigma_theta: 0.0,
                dt_still_s: (now_s - self.last_motion_time_s).max(0.0),
                stroke_onset_s: now_s,
                stroke_onset_pos: pos,
                stroke_path_len: 0.0,
                stroke_disp: 0.0,
                reach_disp: 0.0,
                device: self.device(),
                p_trackpad: self.p_trackpad(),
                is_clutch_pause: now_s < self.clutch_active_until_s,
                stroke_reset: true,
                inflection_triggered: false,
                coalesced: false,
                mean_kappa_stroke: 0.0,
            };
            return self.state;
        }

        // Stage 1: Morrison dimensionless fading-memory quadratic filter + Gibbs anti-ringing guard (#62).
        // Continuous-time 2-stage fast envelope (`tau = 7 ms`) cancels Nyquist jitter & stays polling-rate invariant.
        let alpha_f = 1.0 - (-dt / 0.007).exp();
        let p_fast_next = self.p_fast + (pos - self.p_fast).scale(alpha_f);
        let v_fast_inst = (p_fast_next - self.p_fast).scale(1.0 / dt.max(1e-4));
        self.p_fast = p_fast_next;
        self.v_fast_ema = self.v_fast_ema.scale(1.0 - alpha_f) + v_fast_inst.scale(alpha_f);
        let v_fast = self.v_fast_ema;
        let v_raw_speed = v_fast.norm();

        let p_tp = self.p_trackpad();
        let tau_f = cfg.tau_filter_mouse_s + p_tp * (cfg.tau_filter_trackpad_s - cfg.tau_filter_mouse_s);
        let (hat_pos, v_quad, v_lin, mut hat_acc) = self.morrison.update_with_linear(pos, dt, tau_f);

        // Suppress 3rd-order Gibbs step-stop reverse bounce: if `v_quad` opposes `v_lin` or `v_fast`,
        // exceeds `1.25 * max(v_raw_speed, |v_lin|)`, or raw motion has stopped (`v_raw_speed < 50`),
        // fall back to non-ringing `v_lin` capped at `v_raw_speed`!
        let v_quad_mag = v_quad.norm();
        let v_lin_mag = v_lin.norm();
        let gibbs_bounce = v_quad.dot(v_lin) < 0.0
            || v_quad.dot(v_fast) < 0.0
            || v_quad_mag > 1.25 * v_raw_speed.max(v_lin_mag)
            || v_raw_speed < 50.0;
        let hat_vel = if gibbs_bounce {
            let cap = v_raw_speed;
            if v_lin_mag > cap && v_lin_mag > 1e-6 { v_lin.scale(cap / v_lin_mag) } else { v_lin }
        } else if v_quad_mag > 1.25 * v_raw_speed && v_quad_mag > 1e-6 {
            v_quad.scale(1.25 * v_raw_speed / v_quad_mag)
        } else {
            v_quad
        };
        if v_raw_speed < 40.0 {
            let damp = (v_raw_speed / 40.0).clamp(0.0, 1.0);
            hat_acc = hat_acc.scale(damp);
        }
        let speed = hat_vel.norm();

        // Update stroke geometry.
        self.stroke_path_len += step_dist;
        self.stroke_abs_dx += raw_delta.x.abs();
        self.stroke_abs_dy += raw_delta.y.abs();
        if speed > self.speed_peak_stroke {
            self.speed_peak_stroke = speed;
        }
        let disp = (pos - self.stroke_onset_pos).norm();
        let cur_reach_disp = (pos - self.reach_onset_pos).norm();
        if cur_reach_disp > self.reach_max_disp {
            self.reach_max_disp = cur_reach_disp;
        }
        let rho_straight =
            if self.stroke_path_len > 1e-6 { (disp / self.stroke_path_len).clamp(0.0, 1.0) } else { 1.0 };
        let horiz_axis_ratio = self.stroke_abs_dx / (self.stroke_abs_dx + self.stroke_abs_dy + 1e-6);

        // Check pending trackpad clutch resumption once speed picks back up.
        if self.clutch_pending && speed > 150.0 {
            let heading = hat_vel.scale(1.0 / speed);
            if heading.dot(self.pre_pause_heading) > 0.75 {
                self.l_tp = (self.l_tp + 1.5).clamp(-6.0, 6.0);
                self.clutch_active_until_s = now_s + 0.140;
            }
            self.clutch_pending = false;
        }
        let is_clutch_pause = self.clutch_pending || now_s < self.clutch_active_until_s;

        // Frenet decomposition & equi-affine 2/3 power law.
        let v_eps = cfg.v_eps_px_s.max(1.0);
        let denom_v = speed + v_eps;
        let a_parallel = hat_vel.dot(hat_acc) / denom_v;
        let a_perp = hat_vel.cross(hat_acc) / denom_v;
        let v2_reg = speed * speed + v_eps * v_eps;
        let kappa = hat_vel.cross(hat_acc) / (v2_reg * v2_reg.sqrt());
        let omega = kappa * speed;
        let rho_brake = (-a_parallel).max(0.0) / ((a_parallel * a_parallel + a_perp * a_perp).sqrt() + 1e-6);
        let equi_affine_k = speed * kappa.abs().max(1e-4).cbrt();
        if equi_affine_k > self.k_peak_stroke {
            self.k_peak_stroke = equi_affine_k;
        }
        let gamma_k =
            if self.k_peak_stroke > 1e-6 { (equi_affine_k / self.k_peak_stroke).clamp(0.0, 1.5) } else { 1.0 };
        self.mean_kappa_stroke = 0.85 * self.mean_kappa_stroke + 0.15 * kappa;

        // Noise-gated direction flips (>= 8 px hysteresis per axis) in 350 ms window.
        let flip_hyst = 8.0;
        if pos.x - self.flip_anchor_x >= flip_hyst {
            if self.flip_dir_x == -1 {
                self.push_flip(now_s);
            }
            self.flip_dir_x = 1;
            self.flip_anchor_x = pos.x;
        } else if self.flip_anchor_x - pos.x >= flip_hyst {
            if self.flip_dir_x == 1 {
                self.push_flip(now_s);
            }
            self.flip_dir_x = -1;
            self.flip_anchor_x = pos.x;
        } else if (self.flip_dir_x == 1 && pos.x > self.flip_anchor_x)
            || (self.flip_dir_x == -1 && pos.x < self.flip_anchor_x)
        {
            self.flip_anchor_x = pos.x;
        }

        if pos.y - self.flip_anchor_y >= flip_hyst {
            if self.flip_dir_y == -1 {
                self.push_flip(now_s);
            }
            self.flip_dir_y = 1;
            self.flip_anchor_y = pos.y;
        } else if self.flip_anchor_y - pos.y >= flip_hyst {
            if self.flip_dir_y == 1 {
                self.push_flip(now_s);
            }
            self.flip_dir_y = -1;
            self.flip_anchor_y = pos.y;
        } else if (self.flip_dir_y == 1 && pos.y > self.flip_anchor_y)
            || (self.flip_dir_y == -1 && pos.y < self.flip_anchor_y)
        {
            self.flip_anchor_y = pos.y;
        }
        let n_flip = self.count_recent_flips(now_s, 0.350);

        // Recency-weighted circular angular deviation (exponential decay tau = 180 ms).
        let decay_c = (-dt / 0.180).exp();
        self.circ_cos *= decay_c;
        self.circ_sin *= decay_c;
        self.circ_w *= decay_c;
        let mut inflection_triggered = false;
        if step_dist >= 2.0 {
            let ux = raw_delta.x / step_dist;
            let uy = raw_delta.y / step_dist;
            self.circ_cos += step_dist * ux;
            self.circ_sin += step_dist * uy;
            self.circ_w += step_dist;
        }
        let w_sigma_theta = if self.circ_w > 4.0 {
            let r_bar =
                ((self.circ_cos * self.circ_cos + self.circ_sin * self.circ_sin).sqrt() / self.circ_w).clamp(1e-6, 1.0);
            (-2.0 * r_bar.ln()).max(0.0).sqrt().min(core::f64::consts::PI)
        } else {
            0.0
        };

        // Inflection-triggered evidence forgetting (#28, #58/#62: require both filtered & raw speed > 220 px/s).
        // Clean kappa zero-crossing above hysteresis OR sharp |kappa| spike + coherent re-aim (> 20 deg).
        if speed > 220.0 && v_raw_speed > 220.0 {
            let cur_heading = hat_vel.scale(1.0 / speed);
            let k_thresh = 0.0025;
            let new_sign = if kappa > k_thresh {
                1
            } else if kappa < -k_thresh {
                -1
            } else {
                0
            };
            let clean_crossing = new_sign != 0
                && self.prev_kappa_sign != 0
                && new_sign != self.prev_kappa_sign
                && self.stroke_path_len > 35.0;
            let sharp_reaim = self.had_prev_heading
                && cur_heading.dot(self.prev_heading) < 0.93969 // cos(20 deg)
                && kappa.abs() > 0.006
                && speed < 0.85 * self.speed_peak_stroke;
            if clean_crossing || sharp_reaim {
                inflection_triggered = true;
                self.stroke_onset_s = now_s;
                self.stroke_onset_pos = pos;
                self.stroke_path_len = 0.0;
                self.stroke_abs_dx = 0.0;
                self.stroke_abs_dy = 0.0;
                self.k_peak_stroke = equi_affine_k;
                self.prev_heading = cur_heading;
            }
            if new_sign != 0 {
                self.prev_kappa_sign = new_sign;
            }
            if !self.had_prev_heading {
                self.prev_heading = cur_heading;
                self.had_prev_heading = true;
            } else if !inflection_triggered {
                // Slow reference heading update so >20 deg turns are detected across multiple frames.
                let blended = self.prev_heading.scale(0.85) + cur_heading.scale(0.15);
                let bn = blended.norm();
                if bn > 1e-6 {
                    self.prev_heading = blended.scale(1.0 / bn);
                }
            }
        }
        self.prev_kappa = kappa;

        self.last_raw_pos = pos;
        self.last_time_s = now_s;
        if step_dist >= 2.0 {
            self.push_trail(hat_pos);
        }

        self.state = KinematicState {
            now_s,
            dt_s: dt,
            pos: hat_pos,
            vel: hat_vel,
            acc: hat_acc,
            speed,
            speed_peak_stroke: self.speed_peak_stroke,
            a_parallel,
            a_perp,
            kappa,
            omega,
            rho_brake,
            equi_affine_k,
            gamma_k,
            n_flip,
            rho_straight,
            horiz_axis_ratio,
            w_sigma_theta,
            dt_still_s: (now_s - self.last_motion_time_s).max(0.0),
            stroke_onset_s: self.stroke_onset_s,
            stroke_onset_pos: self.stroke_onset_pos,
            stroke_path_len: self.stroke_path_len,
            stroke_disp: disp,
            reach_disp: self.reach_max_disp,
            device: self.device(),
            p_trackpad: self.p_trackpad(),
            is_clutch_pause,
            stroke_reset: false,
            inflection_triggered,
            coalesced: false,
            mean_kappa_stroke: self.mean_kappa_stroke,
        };
        self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morrison_zero_lag_on_constant_acceleration_at_large_offset() {
        // #44 numeric fix: verify anchor subtraction eliminates cancellation at x = 3000 px.
        let mut f = MorrisonFilter::new();
        let x0 = 3000.0;
        let y0 = 1800.0;
        let vx0 = 900.0;
        let ax = -1200.0;
        let dt = 0.008;
        let tau = 0.025;
        let mut last = (Vec2::ZERO, Vec2::ZERO, Vec2::ZERO);
        for step in 0..40 {
            let t = step as f64 * dt;
            let p = Vec2::new(x0 + vx0 * t + 0.5 * ax * t * t, y0);
            last = f.update(p, dt, tau);
        }
        let t_end = 39.0 * dt;
        let expected_x = x0 + vx0 * t_end + 0.5 * ax * t_end * t_end;
        let expected_vx = vx0 + ax * t_end;
        assert!((last.0.x - expected_x).abs() < 1e-2, "pos err: {}", last.0.x - expected_x);
        assert!((last.1.x - expected_vx).abs() < 2.0, "vel err: {}", last.1.x - expected_vx);
        assert!((last.2.x - ax).abs() < 35.0, "acc err: {}", last.2.x - ax);
    }

    #[test]
    fn coalescer_handles_zero_and_sub_half_ms_bursts() {
        let cfg = PreheatConfig::default();
        let mut pf = PointerFilter::new();
        let s0 = pf.ingest(Vec2::new(100.0, 100.0), 1.0000, &cfg);
        assert!(s0.stroke_reset);
        let s1 = pf.ingest(Vec2::new(102.0, 100.0), 1.0000, &cfg);
        assert!(s1.coalesced);
        assert!(s1.vel.is_finite() && s1.acc.is_finite());
        let s2 = pf.ingest(Vec2::new(104.0, 100.0), 1.0002, &cfg);
        assert!(s2.coalesced);
        let s3 = pf.ingest(Vec2::new(112.0, 100.0), 1.0082, &cfg);
        assert!(!s3.coalesced);
        assert!(s3.speed > 0.0 && s3.speed.is_finite());
    }

    #[test]
    fn clutch_pause_and_device_fingerprint_detect_trackpad() {
        let cfg = PreheatConfig::default();
        let mut pf = PointerFilter::new();
        let mut t = 0.0;
        // Fast rightward swipe without braking.
        for i in 0..15 {
            let x = 100.0 + i as f64 * 8.0;
            pf.ingest(Vec2::new(x, 200.0), t, &cfg);
            t += 0.008;
        }
        // 220 ms mid-transit clutch lift-off pause, then resume in same direction.
        t += 0.220;
        let mut x = 220.0;
        let mut saw_clutch = false;
        for _ in 0..10 {
            x += 8.0;
            let st = pf.ingest(Vec2::new(x, 200.0), t, &cfg);
            saw_clutch |= st.is_clutch_pause;
            t += 0.008;
        }
        assert!(saw_clutch, "mid-transit clutch pause should be flagged");
        pf.ingest_scroll(ScrollInput { now_s: t, delta_x: 0.0, delta_y: 12.0, is_precise: true, ..Default::default() });
        assert_eq!(pf.device(), DeviceClass::Trackpad);
    }

    #[test]
    fn morrison_step_stop_has_zero_gibbs_reverse_bounce() {
        // #62 boss bug regression: a -1500 px/s ramp stopping dead at x = 415 must have ZERO
        // phantom reverse velocity bounce, speed < 40 px/s within 40 ms of stop, and never fire inflection!
        let cfg = PreheatConfig::default();
        let mut pf = PointerFilter::new();
        let dt = 0.008;
        let mut t = 0.0;
        // 200 ms leftward ramp at -1500 px/s ending at x = 415.
        for i in 0..=25 {
            let x = 715.0 - 1500.0 * (i as f64 * dt);
            pf.ingest(Vec2::new(x, 447.0), t, &cfg);
            t += dt;
        }
        // Hold stopped at (415, 447) for 100 ms with realistic +/- 0.5 px sensor jitter.
        let t_stop = t;
        for i in 0..13 {
            let jx = if i % 2 == 0 { 0.4 } else { -0.4 };
            let st = pf.ingest(Vec2::new(415.0 + jx, 447.0), t, &cfg);
            assert!(
                st.vel.x <= 5.0,
                "phantom reverse Gibbs bounce at +{:.0}ms: vx={:.1}",
                (t - t_stop) * 1000.0,
                st.vel.x
            );
            assert!(!st.inflection_triggered, "stopped cursor must never fire inflection_triggered");
            if t - t_stop >= 0.040 {
                assert!(st.speed < 40.0, "speed should decay < 40 px/s by +40ms, got {:.1}", st.speed);
            }
            t += dt;
        }
    }
}
