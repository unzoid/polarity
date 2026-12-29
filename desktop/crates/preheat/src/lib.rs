//! `polarity-preheat` — Pure-Rust, zero-dependency, zero-hot-path-allocation predictive
//! pointer-intent engine for Polarity.
//!
//! Architecture (Master Spec #45 + Verifier Fixes #44):
//! - Slot 1 (`filter`): Stage-0 micro-burst coalescer + stroke-anchored Morrison quadratic filter +
//!   mouse/trackpad fingerprint + Frenet/equi-affine invariants.
//! - Slot 2 (`regime`): 7-regime continuous-time HMM (`log pi_0(r_t)` prior ONLY), scroll taint,
//!   shake/erratic suppression gate, gamepad cadence gate.
//! - Slot 3 (`bridge`, `tau`, `signature`): Single-KF CV-BD (Theorem A, heterogeneous `(w, h)`
//!   buckets) or optional ERV-BD (Theorem B) + Lee dimensionless Braking Sufficiency Ratio `beta(c)` +
//!   EFM path signatures (`SO(2)` irreps) fused in one McFadden conditional logit.
//! - Slot 4 (`adapt`): Session-local in-memory MacKay-moderated 7-DoF online Laplace calibrator +
//!   Srinath precision circuit breaker (zero disk I/O, zero PII).
//! - Slot 5 (`scheduler`, `forecast`): OSLA + MSPRT tiered preheat ladder (`T0Local`/`T1Warm`/`T2Commit`)
//!   with Schmitt hysteresis, `Touch` keepalive, `MouseDown` boost, and lazy `VisualForecast` export.

#![forbid(unsafe_code)]

pub mod adapt;
pub mod bridge;
pub mod config;
pub mod filter;
pub mod forecast;
pub mod regime;
pub mod scheduler;
pub mod signature;
pub mod tau;

pub use config::{
    ADAPT_DIM, Action, CardStatus, DeviceClass, Ellipse2D, FeatureFlags, ForecastCard, HORIZON_COUNT, HudStats,
    InputFrame, MAX_TARGETS, PreheatConfig, REGIME_COUNT, Rect, Regime, ScrollInput, StepOutput, SuppressReason,
    Target, TargetId, TargetPosterior, Tier, Vec2, VisualForecast,
};

use adapt::OnlineCalibrator;
use bridge::{BridgeEngine, combine_log_null};
use config::{logit, logsumexp_slice, sanitize};
use filter::PointerFilter;
use forecast::ForecastTelemetry;
use regime::RegimeTracker;
use scheduler::{CandidateInput, PreheatScheduler};
use signature::EfmSignatureBank;
use tau::HomingTracker;

/// Top-level predictive preheat engine. Strictly stack-backed (`MAX_TARGETS = 128`) with zero
/// heap allocations on `on_mouse_move`, `on_mouse_down`, `on_scroll`, and `visual_forecast`.
#[derive(Clone, Debug)]
pub struct PreheatEngine {
    cfg: PreheatConfig,
    filter: PointerFilter,
    regime: RegimeTracker,
    bridge: BridgeEngine,
    homing: HomingTracker,
    efm: EfmSignatureBank,
    adapt: OnlineCalibrator,
    scheduler: PreheatScheduler,
    telemetry: ForecastTelemetry,

    // Throttling & cached output state.
    last_score_s: f64,
    last_output: StepOutput,
    last_pos: Vec2,
    last_now_s: f64,

    // Fixed stack scratch buffers for K <= MAX_TARGETS (zero hot-path allocations).
    posteriors: [TargetPosterior; MAX_TARGETS],
    posterior_len: usize,
    cached_bounds: [(TargetId, Rect); MAX_TARGETS],
    cached_bounds_len: usize,
    // Saved decision-time conditional-logit design matrix `[null, card_1, ..., card_K]` (#55 fix #5).
    // Captured ONLY during active intent (`p_null < 0.85`), never overwritten by post-stop idle dwell!
    decision_features: [[f64; ADAPT_DIM]; MAX_TARGETS + 1],
    decision_probs: [f64; MAX_TARGETS + 1],
    decision_ids: [TargetId; MAX_TARGETS + 1],
    decision_len: usize,
    decision_time_s: f64,
}

impl PreheatEngine {
    /// Create a new engine with the supplied configuration.
    pub fn new(config: PreheatConfig) -> Self {
        let adapt = OnlineCalibrator::new(&config);
        Self {
            cfg: config,
            filter: PointerFilter::new(),
            regime: RegimeTracker::new(),
            bridge: BridgeEngine::new(),
            homing: HomingTracker::new(),
            efm: EfmSignatureBank::new(),
            adapt,
            scheduler: PreheatScheduler::new(),
            telemetry: ForecastTelemetry::new(),
            last_score_s: f64::NEG_INFINITY,
            last_output: StepOutput::default(),
            last_pos: Vec2::ZERO,
            last_now_s: 0.0,
            posteriors: [TargetPosterior::default(); MAX_TARGETS],
            posterior_len: 0,
            cached_bounds: [(0, Rect::default()); MAX_TARGETS],
            cached_bounds_len: 0,
            decision_features: [[0.0; ADAPT_DIM]; MAX_TARGETS + 1],
            decision_probs: [0.0; MAX_TARGETS + 1],
            decision_ids: [0; MAX_TARGETS + 1],
            decision_len: 0,
            decision_time_s: f64::NEG_INFINITY,
        }
    }

    #[inline]
    pub fn config(&self) -> &PreheatConfig {
        &self.cfg
    }

    /// Reset all transient kinematic, bridging, signature, and scheduling state (retains config).
    pub fn reset(&mut self) {
        *self = Self::new(self.cfg);
    }

    /// Notify the engine that a preheated card's assets finished loading (for debug HUD `Ready` badge).
    pub fn set_card_ready(&mut self, id: TargetId) {
        self.telemetry.set_status(id, CardStatus::Ready, self.last_now_s);
    }

    /// Ingest a scroll impulse (mouse wheel, trackpad, or touch pan).
    pub fn on_scroll(&mut self, scroll: ScrollInput) {
        self.filter.ingest_scroll(scroll);
        // Reconstruct lightweight target views from cached bounds to taint cards under cursor immediately.
        let mut tmp_targets = [Target::default(); MAX_TARGETS];
        let n = self.cached_bounds_len.min(MAX_TARGETS);
        for i in 0..n {
            tmp_targets[i] =
                Target { id: self.cached_bounds[i].0, bounds: self.cached_bounds[i].1, ..Default::default() };
        }
        self.regime.on_scroll(scroll, self.last_pos, &tmp_targets[..n]);
        self.last_now_s = scroll.now_s;
    }

    /// Handle pointer leaving the window: reset kinematics and cancel active speculative work.
    pub fn on_mouse_exit(&mut self, now_s: f64) -> StepOutput {
        self.regime.on_mouse_exit();
        self.bridge.reset();
        self.efm.reset();
        self.homing.reset();
        let mut out = StepOutput {
            p_null: 1.0,
            regime: Regime::ChromeExit,
            suppressed: Some(SuppressReason::Quiescent),
            device: self.filter.device(),
            ..StepOutput::default()
        };
        self.scheduler.cancel_all(now_s, &mut out, self.cfg.cancel_cooldown_s);
        self.posterior_len = 0;
        self.last_output = out;
        self.last_now_s = now_s;
        out
    }

    /// Immediate Tier-2 commit on left `MouseDown` over a valid card (Shopify 80–200 ms free lead).
    pub fn on_mouse_down(&mut self, pos: Vec2, now_s: f64, targets: &[Target]) -> Option<Action> {
        self.last_pos = pos;
        self.last_now_s = now_s;
        for t in targets.iter().take(MAX_TARGETS) {
            if t.bounds.contains(pos) {
                let act = self.scheduler.on_mouse_down(t, now_s);
                if let Some(Action::Trigger { id, .. }) = act {
                    self.telemetry.set_status(id, CardStatus::Fetching, now_s);
                }
                return act;
            }
        }
        None
    }

    /// Handle keyboard / gamepad focus navigation with inter-step cadence gating (#31 / #44).
    pub fn on_focus_move(&mut self, target_id: TargetId, now_s: f64) -> Option<Action> {
        self.last_now_s = now_s;
        let rapid = self.regime.on_focus_step(now_s);
        let act = self.scheduler.on_focus_move(target_id, now_s, rapid);
        if let Some(Action::Trigger { id, tier, .. }) = act
            && tier >= Tier::T1Warm
        {
            self.telemetry.set_status(id, CardStatus::Fetching, now_s);
        }
        act
    }

    /// Ground-truth feedback when the user clicks/opens `clicked_id` (updates online calibrator + HUD).
    pub fn on_click_outcome(&mut self, clicked_id: TargetId, now_s: f64, saved_ms: u32) {
        self.last_now_s = now_s;
        let prev_tier = self.scheduler.clear_slot(clicked_id);
        let was_preheated = prev_tier >= Tier::T1Warm;
        self.telemetry.record_click(clicked_id, was_preheated, saved_ms, now_s);

        if prev_tier == Tier::T2Commit {
            self.adapt.record_t2_outcome(true, now_s);
        }

        // Update unsupervised wrist-arc bias on clean 0-flip clicks (#28).
        let kin = *self.filter.state();
        if kin.n_flip == 0 && kin.stroke_path_len > 60.0 {
            let disp = kin.pos - kin.stroke_onset_pos;
            let dn = disp.norm();
            if dn > 20.0 {
                self.adapt.observe_clean_click_arc(
                    disp.x / dn,
                    disp.y / dn,
                    kin.mean_kappa_stroke,
                    self.cfg.flags.use_online_adapt && self.cfg.flags.use_wrist_arc_comp,
                );
            }
        }

        // Online 7-DoF Laplace update against the decision-time conditional-logit snapshot (#55 fix #5).
        let m = self.decision_len;
        if m >= 2
            && (now_s - self.decision_time_s) <= 1.2
            && let Some(chosen_idx) = self.decision_ids[1..m].iter().position(|&id| id == clicked_id).map(|i| i + 1)
        {
            self.adapt.update_conditional_logit(
                &self.decision_features[..m],
                &self.decision_probs[..m],
                chosen_idx,
                self.cfg.flags.use_online_adapt,
            );
            self.decision_len = 0;
        }
    }

    /// Ground-truth negative (`y = 0`) feedback when a speculative preheat expires without a click.
    pub fn on_preheat_expired(&mut self, expired_id: TargetId, now_s: f64) {
        self.last_now_s = now_s;
        let prev_tier = self.scheduler.clear_slot(expired_id);
        if prev_tier >= Tier::T1Warm {
            self.telemetry.record_wasted(expired_id, now_s);
        }
        if prev_tier == Tier::T2Commit {
            self.adapt.record_t2_outcome(false, now_s);
        }
        // Only apply y = 0 update if an actual T1/T2 preheat expired and matches the decision-time snapshot (#55 fix #5).
        let m = self.decision_len;
        if prev_tier >= Tier::T1Warm
            && m >= 2
            && (now_s - self.decision_time_s) <= 2.0
            && self.decision_ids[1..m].contains(&expired_id)
        {
            self.adapt.update_conditional_logit(
                &self.decision_features[..m],
                &self.decision_probs[..m],
                0, // Null hypothesis y = 0 calibrates b_0!
                self.cfg.flags.use_online_adapt,
            );
            self.decision_len = 0;
        }
    }

    /// Fast pointer-move ingest (< 3 us) + throttled full K-card scoring (<= 125 Hz unless `score_every_event`).
    pub fn on_mouse_move(&mut self, pos: Vec2, frame: &InputFrame, targets: &[Target]) -> StepOutput {
        self.last_pos = pos;
        self.last_now_s = frame.now_s;
        self.telemetry.held_bytes = frame.held_bytes;

        // Cache current target bounds (stack-only) for scroll taint & lazy visual forecast.
        let k = targets.len().min(MAX_TARGETS);
        self.cached_bounds_len = k;
        for i in 0..k {
            self.cached_bounds[i] = (targets[i].id, targets[i].bounds);
        }

        // Compute characteristic local card pitch L_card for dimensionless EFM scaling.
        let card_pitch = if k > 0 { targets[0].bounds.w.clamp(120.0, 400.0) } else { 285.0 };

        // --- Slot 1: Signal conditioning, coalescer, Morrison filter, Frenet/equi-affine ---
        let prev_peak = self.filter.state().speed_peak_stroke;
        let prev_dur = (frame.now_s - self.filter.state().stroke_onset_s).max(0.0);
        let kin = self.filter.ingest(pos, frame.now_s, &self.cfg);
        if kin.stroke_reset && prev_peak > 200.0 {
            self.adapt.observe_swipe(prev_peak, prev_dur, self.cfg.flags.use_online_adapt);
        }
        if kin.coalesced {
            let mut out = self.last_output;
            out.action_len = 0;
            out.actions = [None; 6];
            return out;
        }

        // Advance fast continuous-time bridging KF & EFM signature banks on every non-coalesced event.
        let heading = if kin.speed > 1.0 { kin.vel.scale(1.0 / kin.speed) } else { Vec2::new(1.0, 0.0) };
        let wrist_k0 = self.adapt.wrist_kappa0(heading.x, heading.y);
        self.bridge.ingest(&kin, self.adapt.v_scale_ratio(), wrist_k0, &self.cfg);
        self.efm.ingest(
            kin.pos,
            kin.dt_s,
            self.adapt.t_scale(),
            card_pitch,
            kin.stroke_reset,
            kin.inflection_triggered,
        );

        // Throttle full K-card scoring to <= 125 Hz (8 ms) unless `score_every_event` is set.
        if !self.cfg.flags.score_every_event && (frame.now_s - self.last_score_s) < self.cfg.score_interval_s {
            let mut out = self.last_output;
            out.action_len = 0;
            out.actions = [None; 6];
            return out;
        }
        self.last_score_s = frame.now_s;

        // --- Slot 2: 7-Regime Continuous-Time HMM, scroll taint & shake gate ---
        let reg = self.regime.update(&kin, frame, &targets[..k], &self.cfg);

        // Quiescent / host-gated fast-path: skip K-card loop entirely (0 us).
        if reg.fast_path_quiescent || k == 0 {
            let mut out = StepOutput {
                p_null: 1.0,
                regime: reg.regime,
                suppressed: reg.suppress,
                device: kin.device,
                ..StepOutput::default()
            };
            self.posterior_len = 0;
            // Still run scheduler cancellation on hard host states (Resize/Occluded/Unfocused/Scroll).
            if matches!(
                reg.suppress,
                Some(
                    SuppressReason::Resizing
                        | SuppressReason::Occluded
                        | SuppressReason::Unfocused
                        | SuppressReason::ScrollCooldown
                )
            ) {
                self.scheduler.cancel_all(frame.now_s, &mut out, self.cfg.cancel_cooldown_s);
            }
            self.last_output = out;
            return out;
        }

        // --- Slot 3: Unified Generative + Residual Conditional Logit ---
        self.bridge.prepare_buckets(&targets[..k], frame.now_s, &self.cfg);
        self.homing.update(&kin, &targets[..k]);
        self.efm.extract_global();

        let mut logits = [f64::NEG_INFINITY; MAX_TARGETS + 1];
        let mut features = [[0.0f64; ADAPT_DIM]; MAX_TARGETS + 1];
        let mut evals = [bridge::BridgeTargetEval::default(); MAX_TARGETS];
        let mut tainted = [false; MAX_TARGETS];

        // Spatial prior over K visible targets: log(1 / K).
        let log_spatial_prior = -(k as f64).ln();
        let mut min_card_dist = f64::INFINITY;

        for i in 0..k {
            let t = &targets[i];
            let d = t.bounds.distance_to_point(kin.pos);
            if d < min_card_dist {
                min_card_dist = d;
            }
            let is_tainted = t.newly_revealed || self.regime.is_tainted(t.id, kin.pos, frame.now_s);
            tainted[i] = is_tainted;

            let bev = self.bridge.evaluate_target(t, frame.now_s, &self.cfg);
            evals[i] = bev;
            let tev = self.homing.evaluate(t, &kin, is_tainted, &self.cfg);
            let efm_score = self.efm.score_target(t, kin.pos, &self.cfg);

            // Card feature vector: [bridge, tau, efm, homing, 0, 0, 0]
            let x = [bev.log_bf, tev.log_tau, efm_score, tev.log_homing, 0.0, 0.0, 0.0];
            features[i + 1] = x;
            let z = self.adapt.moderated_logit(&x, self.cfg.flags.use_online_adapt) + log_spatial_prior;
            logits[i + 1] = sanitize(z, -60.0, 60.0, -40.0);
        }

        // Composite Null logit z_0 (#44 fix #1: HMM supplies ONLY prior log-odds, bridge supplies H0_rest vs H0_free!).
        let log_pi_free = 0.50_f64.ln();
        let log_pi_rest = 0.50_f64.ln();
        let bridge_null = combine_log_null(log_pi_free, log_pi_rest, self.bridge.rest_vs_free_log_bf(kin.reach_disp));
        let hmm_prior_logit = if self.cfg.flags.use_regime_hmm { logit(reg.p_null_prior) } else { 0.0 };
        let speed_ratio = kin.speed / self.adapt.v_scale().max(100.0);
        let null_sig = self.efm.null_residual(speed_ratio, min_card_dist, reg.chrome_ray, &self.cfg);

        // Null feature vector: [bridge_null, 0, 0, 0, hmm_prior_logit, 1.0 (b_0), null_sig]
        let x0 = [bridge_null, 0.0, 0.0, 0.0, hmm_prior_logit, 1.0, null_sig];
        features[0] = x0;
        logits[0] = sanitize(self.adapt.moderated_logit(&x0, self.cfg.flags.use_online_adapt), -60.0, 60.0, 0.0);

        // Softmax over [Null, 1..=K] -> exact probability simplex sum(P) == 1.0!
        let m = k + 1;
        let lse = logsumexp_slice(&logits[..m]);
        let mut probs = [0.0f64; MAX_TARGETS + 1];
        let mut p_sum = 0.0;
        for i in 0..m {
            let p = if lse.is_finite() && logits[i].is_finite() { (logits[i] - lse).exp() } else { 0.0 };
            probs[i] = p;
            p_sum += p;
        }
        if p_sum > 0.0 && p_sum.is_finite() {
            let inv = 1.0 / p_sum;
            for p in &mut probs[..m] {
                *p *= inv;
            }
        } else {
            probs[0] = 1.0;
        }
        let p_null = probs[0];

        // Save decision-time snapshot ONLY during active intent (`p_null < 0.85`), never post-stop dwell (#55 fix #5).
        if p_null < 0.85 {
            self.decision_len = m;
            self.decision_time_s = frame.now_s;
            self.decision_features[..m].copy_from_slice(&features[..m]);
            self.decision_probs[..m].copy_from_slice(&probs[..m]);
            self.decision_ids[0] = 0;
            for i in 0..k {
                self.decision_ids[i + 1] = targets[i].id;
            }
        }

        // Build candidate inputs & posterior table on stack.
        let mut cand_buf = [CandidateInput::default(); MAX_TARGETS];
        self.posterior_len = k;
        for i in 0..k {
            let t = &targets[i];
            let p = probs[i + 1];
            cand_buf[i] = CandidateInput::from_eval(t, p, &evals[i], tainted[i], &self.cfg);
            self.posteriors[i] = TargetPosterior {
                id: t.id,
                prob: p,
                eta_s: evals[i].eta_s,
                active_tier: self.scheduler.active_tier(t.id),
            };
        }

        // --- Slot 5: OSLA + MSPRT Tiered Scheduler ---
        let mut out = StepOutput {
            p_null,
            regime: reg.regime,
            suppressed: reg.suppress,
            device: kin.device,
            ..StepOutput::default()
        };
        let stroke_age_s = (frame.now_s - kin.stroke_onset_s).max(0.0);
        self.scheduler.step(
            &cand_buf[..k],
            p_null,
            reg.regime,
            reg.suppress,
            stroke_age_s,
            frame,
            &self.adapt,
            &self.cfg,
            &mut out,
        );

        // Sync updated active_tier back to posteriors & telemetry status.
        for act in out.iter_actions() {
            match act {
                Action::Trigger { id, tier, .. } if tier >= Tier::T1Warm => {
                    self.telemetry.set_status(id, CardStatus::Fetching, frame.now_s);
                }
                Action::Cancel { id, .. } => {
                    self.telemetry.set_status(id, CardStatus::Idle, frame.now_s);
                }
                _ => {}
            }
        }
        for i in 0..k {
            self.posteriors[i].active_tier = self.scheduler.active_tier(self.posteriors[i].id);
        }

        self.last_output = out;
        out
    }

    /// Borrow the latest per-target posterior distribution (zero allocations).
    #[inline]
    pub fn score_distribution(&self) -> &[TargetPosterior] {
        &self.posteriors[..self.posterior_len]
    }

    /// Lazily build stack-allocated `VisualForecast` for the debug overlay (zero work when overlay is OFF).
    pub fn visual_forecast(&self) -> VisualForecast {
        let kin = self.filter.state();
        let heading = if kin.speed > 1.0 { kin.vel.scale(1.0 / kin.speed) } else { Vec2::new(1.0, 0.0) };
        let wrist_k0 = self.adapt.wrist_kappa0(heading.x, heading.y);
        self.telemetry.build_forecast(
            &self.filter,
            kin,
            self.score_distribution(),
            &self.cached_bounds[..self.cached_bounds_len],
            self.last_output.p_null,
            self.last_output.regime,
            self.last_output.suppressed,
            self.last_output.device,
            wrist_k0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Build a 5x12 = 60-card dense Polarity shelf grid (~1920x1080 viewport).
    fn dense_grid_60() -> [Target; 60] {
        let mut arr = [Target::default(); 60];
        let mut idx = 0;
        for row in 0..5 {
            for col in 0..12 {
                arr[idx] = Target {
                    id: (idx + 1) as u64,
                    bounds: Rect::new(40.0 + col as f64 * 152.0, 96.0 + row as f64 * 180.0, 140.0, 160.0),
                    ..Default::default()
                };
                idx += 1;
            }
        }
        arr
    }

    #[test]
    fn simplex_sum_is_one_and_no_nan_across_pathological_inputs() {
        let mut cfg = PreheatConfig::default();
        cfg.flags.score_every_event = true;
        let mut eng = PreheatEngine::new(cfg);
        let targets = dense_grid_60();

        // Test dt=0, 0.1ms burst, 10s gap, v=0, d=0 (cursor dead center on card 1).
        let samples = [
            (Vec2::new(110.0, 176.0), 0.0000),
            (Vec2::new(110.0, 176.0), 0.0000),  // dt = 0, d = 0, v = 0
            (Vec2::new(110.5, 176.0), 0.0001),  // 0.1 ms micro-burst
            (Vec2::new(110.5, 176.0), 10.0001), // 10 s gap
            (Vec2::new(140.0, 190.0), 10.0161),
            (Vec2::new(185.0, 210.0), 10.0321),
        ];

        for (pos, t) in samples {
            let frame = InputFrame { now_s: t, viewport_w: 1920.0, viewport_h: 1080.0, ..Default::default() };
            let out = eng.on_mouse_move(pos, &frame, &targets);
            assert!(out.p_null.is_finite() && (0.0..=1.0).contains(&out.p_null));
            let sum_cards: f64 = eng.score_distribution().iter().map(|p| p.prob).sum();
            let total = out.p_null + sum_cards;
            assert!((total - 1.0).abs() < 1e-9, "simplex violated: total={total}");
            for p in eng.score_distribution() {
                assert!(p.prob.is_finite() && p.eta_s.is_finite());
            }
        }
    }

    #[test]
    fn zero_trigger_under_scroll_shake_tremor_and_host_gates() {
        let mut cfg = PreheatConfig::default();
        cfg.flags.score_every_event = true;
        let mut eng = PreheatEngine::new(cfg);
        let targets = dense_grid_60();

        // 1. Parked 10 Hz physiological tremor (~1.5 px amplitude) directly over Card 1 -> ZERO triggers.
        for i in 0..40 {
            let t = i as f64 * 0.016;
            let jitter = if i % 2 == 0 { 1.2 } else { -1.2 };
            let out = eng.on_mouse_move(
                Vec2::new(110.0 + jitter, 176.0),
                &InputFrame { now_s: t, viewport_w: 1920.0, viewport_h: 1080.0, ..Default::default() },
                &targets,
            );
            assert!(
                !out.iter_actions().any(|a| matches!(a, Action::Trigger { tier, .. } if tier >= Tier::T1Warm)),
                "tremor must never trigger T1/T2"
            );
        }

        // 2. Violent shake test (#37): alternating +/- 60 px every 24 ms -> ZERO T1/T2 triggers.
        let mut t = 2.0;
        for i in 0..30 {
            let x = 500.0 + if i % 2 == 0 { 65.0 } else { -65.0 };
            let out = eng.on_mouse_move(
                Vec2::new(x, 400.0),
                &InputFrame { now_s: t, viewport_w: 1920.0, viewport_h: 1080.0, ..Default::default() },
                &targets,
            );
            if i >= 6 {
                assert_eq!(out.suppressed, Some(SuppressReason::ShakeErratic));
                assert!(!out.iter_actions().any(|a| matches!(a, Action::Trigger { .. })));
            }
            t += 0.024;
        }

        // 3. Active scroll cooldown -> ZERO triggers.
        eng.on_scroll(ScrollInput {
            now_s: 5.0,
            delta_x: 0.0,
            delta_y: 120.0,
            is_precise: true,
            scroll_velocity_px_s: 400.0,
            ..Default::default()
        });
        let out_scroll = eng.on_mouse_move(
            Vec2::new(500.0, 400.0),
            &InputFrame { now_s: 5.08, scroll_velocity_px_s: 150.0, ..Default::default() },
            &targets,
        );
        assert_eq!(out_scroll.suppressed, Some(SuppressReason::ScrollCooldown));
        assert!(!out_scroll.iter_actions().any(|a| matches!(a, Action::Trigger { .. })));

        // 4. Resize / Occluded / Unfocused -> ZERO triggers.
        for frame in [
            InputFrame { now_s: 6.0, is_resizing: true, ..Default::default() },
            InputFrame { now_s: 6.1, is_occluded: true, ..Default::default() },
            InputFrame { now_s: 6.2, is_focused: false, ..Default::default() },
        ] {
            let out = eng.on_mouse_move(Vec2::new(500.0, 400.0), &frame, &targets);
            assert!(out.suppressed.is_some());
            assert!(!out.iter_actions().any(|a| matches!(a, Action::Trigger { .. })));
        }
    }

    #[test]
    fn ballistic_approach_and_homing_locks_onto_target_card_and_mouse_down_boosts() {
        let mut cfg = PreheatConfig::default();
        cfg.flags.score_every_event = true;
        let mut eng = PreheatEngine::new(cfg);
        let targets = dense_grid_60();
        let goal = targets[17]; // Row 1, Col 5 -> center ~(870, 356)
        let start = Vec2::new(120.0, 176.0);
        let end = goal.bounds.center();

        let mut saw_t1_or_t2_on_goal = false;
        let mut fired_on_wrong_card = false;
        // Minimum-jerk bell-shaped pointing movement over 420 ms at 125 Hz.
        let steps = 54;
        for i in 0..=steps {
            let t = 1.0 + i as f64 * 0.008;
            let s = (i as f64 / steps as f64).min(1.0);
            let mj = 10.0 * s.powi(3) - 15.0 * s.powi(4) + 6.0 * s.powi(5);
            let pos = Vec2::new(start.x + (end.x - start.x) * mj, start.y + (end.y - start.y) * mj);
            let frame = InputFrame { now_s: t, viewport_w: 1920.0, viewport_h: 1080.0, ..Default::default() };
            let out = eng.on_mouse_move(pos, &frame, &targets);
            for act in out.iter_actions() {
                if let Action::Trigger { id, tier, .. } = act
                    && tier >= Tier::T1Warm
                {
                    if id == goal.id {
                        saw_t1_or_t2_on_goal = true;
                    } else if tier == Tier::T2Commit {
                        fired_on_wrong_card = true;
                    }
                }
            }
        }
        assert!(saw_t1_or_t2_on_goal, "engine should preheat goal card before/at arrival");
        assert!(!fired_on_wrong_card, "should NOT commit T2 on intermediate pass-through cards");

        // MouseDown on goal promotes cleanly and click outcome records hit + saved_ms.
        let _ = eng.on_mouse_down(end, 1.45, &targets);
        eng.on_click_outcome(goal.id, 1.52, 180);
        let vf = eng.visual_forecast();
        assert_eq!(vf.hud.hits, 1);
        assert_eq!(vf.hud.saved_last_ms, 180);
        assert!(vf.trail_len > 0);
    }

    #[test]
    fn latency_budget_k60_is_well_under_budget() {
        let mut cfg = PreheatConfig::default();
        cfg.flags.score_every_event = true;
        let mut eng = PreheatEngine::new(cfg);
        let targets = dense_grid_60();

        // Warm up stroke.
        for i in 0..10 {
            let t = i as f64 * 0.008;
            let _ = eng.on_mouse_move(
                Vec2::new(100.0 + i as f64 * 12.0, 200.0 + i as f64 * 5.0),
                &InputFrame { now_s: t, viewport_w: 1920.0, viewport_h: 1080.0, ..Default::default() },
                &targets,
            );
        }

        let iters = 200usize;
        let t0 = Instant::now();
        for i in 0..iters {
            let t = 0.08 + (i + 1) as f64 * 0.008;
            let _ = eng.on_mouse_move(
                Vec2::new(220.0 + i as f64 * 2.0, 250.0 + i as f64 * 0.5),
                &InputFrame { now_s: t, viewport_w: 1920.0, viewport_h: 1080.0, ..Default::default() },
                &targets,
            );
        }
        let avg_us = t0.elapsed().as_secs_f64() * 1e6 / iters as f64;
        // Even in unoptimized debug builds, pure-stack math must stay fast (< 500 us debug, < 50 us release).
        let cap_us = if cfg!(debug_assertions) { 500.0 } else { 50.0 };
        assert!(avg_us < cap_us, "K=60 avg latency {avg_us:.1} us exceeded {cap_us} us cap");
    }
}
