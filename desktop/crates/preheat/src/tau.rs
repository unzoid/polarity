//! Slot 3b — Lee's General Tau-Dot pass-through suppression via the dimensionless
//! Braking Sufficiency Ratio `beta(c)` (#26, #44 sign lock) + equi-affine curvature-braking
//! decoupling (`gamma_K`) + submovement homing evidence (`ell_homing`).

use crate::config::{PreheatConfig, Target, TargetId, Vec2, sanitize};
use crate::filter::KinematicState;

/// Per-target output from Slot 3b.
#[derive(Clone, Copy, Debug, Default)]
pub struct TauHomingEval {
    /// Lee tau-dot / braking-sufficiency log-evidence (positive for valid stop zone, negative for pass-through).
    pub log_tau: f64,
    /// Submovement homing / verified post-deceleration dwell log-evidence (strictly 0 if scroll-tainted or clutch-paused).
    pub log_homing: f64,
}

/// Dimensionless Braking Sufficiency Ratio (#44 sign lock):
/// `beta(c) = (-a_parallel * d_c) / (gamma_os * (v_parallel^2 + v_eps^2))`
/// - `beta >= 0.5`: constant-deceleration stopping distance lies inside or before distance `d_c` (stopping envelope!).
/// - `0 < beta < 0.5`: cursor cannot stop before `d_c` at current deceleration (pass-through!).
/// - `beta <= 0`: accelerating or not braking.
#[inline]
pub fn braking_sufficiency_ratio(a_parallel: f64, d_c: f64, v_parallel: f64, v_eps: f64, gamma_os: f64) -> f64 {
    if d_c <= 0.0 || v_parallel <= 0.0 {
        return 0.0;
    }
    let denom = gamma_os.max(0.5) * (v_parallel * v_parallel + v_eps * v_eps);
    ((-a_parallel) * d_c) / denom
}

/// Tracks hovered card dwell & Type 1 overshoot reversal for Slot 3b homing evidence.
#[derive(Clone, Debug, Default)]
pub struct HomingTracker {
    hovered_id: Option<TargetId>,
    hover_enter_s: f64,
    hover_had_braking: bool,
    last_exited_id: Option<TargetId>,
    last_exit_s: f64,
    last_exit_dir: Vec2,
}

impl HomingTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Update hovered/exited card state on each scoring tick.
    pub fn update(&mut self, kin: &KinematicState, targets: &[Target]) {
        let mut current_hover = None;
        for t in targets {
            if t.bounds.contains(kin.pos) {
                current_hover = Some(t.id);
                break;
            }
        }
        if current_hover != self.hovered_id {
            if let Some(prev) = self.hovered_id {
                self.last_exited_id = Some(prev);
                self.last_exit_s = kin.now_s;
                self.last_exit_dir = if kin.speed > 10.0 { kin.vel.scale(1.0 / kin.speed) } else { Vec2::ZERO };
            }
            self.hovered_id = current_hover;
            self.hover_enter_s = kin.now_s;
            self.hover_had_braking = kin.a_parallel < -150.0 || kin.speed < 0.45 * kin.speed_peak_stroke.max(1.0);
        } else if current_hover.is_some() && (kin.a_parallel < -150.0 || kin.speed < 120.0) {
            self.hover_had_braking = true;
        }
    }

    /// Evaluate Slot 3b `(log_tau, log_homing)` for candidate `target`.
    pub fn evaluate(
        &self,
        target: &Target,
        kin: &KinematicState,
        is_scroll_tainted: bool,
        cfg: &PreheatConfig,
    ) -> TauHomingEval {
        let mut log_tau = 0.0;
        let center = target.bounds.center();
        let to_card = center - kin.pos;
        let d_center = to_card.norm();
        let inside = target.bounds.contains(kin.pos);

        if cfg.flags.use_tau_gate && kin.speed > 40.0 {
            let v_dir = kin.vel.scale(1.0 / kin.speed);
            let u_card = if d_center > 1e-6 { to_card.scale(1.0 / d_center) } else { v_dir };
            let v_par = kin.vel.dot(u_card);

            if v_par > 20.0 {
                // Compute entry/exit distances along approach ray (or projected bounds if slightly off-center).
                let (d_entry, d_exit) = target.bounds.ray_entry_exit(kin.pos, u_card).unwrap_or_else(|| {
                    let half = 0.5 * target.bounds.min_dim();
                    ((d_center - half).max(0.0), d_center + half)
                });
                let v_eps = cfg.v_eps_px_s;

                if kin.a_parallel >= 0.0 {
                    // Accelerating phase: strongly penalize intermediate cards too close to brake onto.
                    let min_stop_horizon = 0.08 * v_par;
                    if d_exit < min_stop_horizon && !inside {
                        let frac = (1.0 - d_exit / min_stop_horizon.max(1.0)).clamp(0.0, 1.0);
                        log_tau = -2.2 * frac;
                    }
                } else if kin.a_parallel < -200.0
                    && kin.rho_brake > 0.50
                    && ((kin.kappa.abs() <= 0.0015 && kin.rho_brake >= 0.80) || kin.gamma_k < 0.72)
                {
                    // #55 fix #4: straight-reach braking (|kappa| <= 0.0015 & rho_brake >= 0.80) evaluates beta(c) immediately;
                    // curved sweeps still require equi-affine collapse gamma_k < 0.72 so turning slowdown doesn't misfire!
                    // beta(c) = (-a_parallel * d_c) / (gamma_os * (v_par^2 + v_eps^2))
                    // Equivalently tau_dot = 1 - beta:
                    //   beta >= 0.5  <=> tau_dot <= 0.5 (stops inside/before c)
                    //   0 < beta < 0.5 <=> 0.5 < tau_dot < 1.0 (pass-through!)
                    // 12% primary undershoot allowance before d_entry (Elliott 2010).
                    let d_entry_eff = d_entry * 0.88;
                    let beta_entry = braking_sufficiency_ratio(kin.a_parallel, d_entry_eff, v_par, v_eps, cfg.gamma_os);
                    let beta_exit = braking_sufficiency_ratio(kin.a_parallel, d_exit, v_par, v_eps, cfg.gamma_os);
                    let beta_center = braking_sufficiency_ratio(kin.a_parallel, d_center, v_par, v_eps, cfg.gamma_os);

                    if beta_exit < 0.35 && !inside {
                        // Guaranteed pass-through: even at card exit, braking sufficiency is far below 0.5!
                        let shortfall = ((0.35 - beta_exit) / 0.35).clamp(0.0, 1.0);
                        log_tau = -2.4 * shortfall;
                    } else if beta_exit >= 0.45 && beta_entry <= 0.75 {
                        // Stopping envelope brackets this card (`beta` crosses 0.5 across [d_entry_eff, d_exit])!
                        let dist_from_ideal = (beta_center - 0.55).abs();
                        log_tau = 1.8 * (-2.0 * dist_from_ideal * dist_from_ideal).exp();
                    } else if beta_entry > 0.85 {
                        // Stopping well short of this card (too far away).
                        let excess = ((beta_entry - 0.85) / 1.5).clamp(0.0, 1.0);
                        log_tau = -1.2 * excess;
                    }
                }
            }
        }

        // Submovement homing & verified post-deceleration dwell (strictly gated on !scroll_tainted && !clutch_pause).
        let mut log_homing = 0.0;
        if !is_scroll_tainted && !kin.is_clutch_pause {
            if inside && self.hovered_id == Some(target.id) {
                let dwell_s = (kin.now_s - self.hover_enter_s).max(0.0);
                // #60 fix #3: strong post-reach inside-card arrival lock prevents 1 px dwell tremor
                // from shaking posterior off the goal card right before mousedown.
                if kin.reach_disp >= 24.0 && kin.speed < 140.0 && kin.dt_still_s < 0.85 {
                    log_homing += 1.35 + (1.0 + dwell_s / 0.08).ln().min(1.8);
                } else {
                    // Type 2/3 corrective homing inside card: low speed after a real movement stroke.
                    let slow_after_peak =
                        kin.speed_peak_stroke > 120.0 && kin.speed < 0.25 * kin.speed_peak_stroke && kin.speed < 220.0;
                    if slow_after_peak {
                        log_homing += 1.1;
                    }
                    // Verified post-deceleration dwell (requires prior braking or real entry motion, not parked jitter).
                    if self.hover_had_braking && dwell_s >= 0.025 && kin.speed < 180.0 && kin.dt_still_s < 0.85 {
                        log_homing += (1.0 + dwell_s / 0.08).ln().min(2.2);
                    }
                }
            } else if self.last_exited_id == Some(target.id) {
                // Type 1 overshoot reversal: debounced >= 40 ms after exiting card, velocity now reverses back into card.
                let since_exit = kin.now_s - self.last_exit_s;
                if (0.040..=0.220).contains(&since_exit) && kin.speed > 40.0 && d_center > 1e-6 {
                    let u_back = to_card.scale(1.0 / d_center);
                    let v_dir = kin.vel.scale(1.0 / kin.speed);
                    if v_dir.dot(u_back) > 0.70 && v_dir.dot(self.last_exit_dir) < -0.35 {
                        log_homing += 1.4;
                    }
                }
            }
        }

        TauHomingEval { log_tau: sanitize(log_tau, -4.0, 3.0, 0.0), log_homing: sanitize(log_homing, 0.0, 3.5, 0.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Rect;

    #[test]
    fn braking_sufficiency_sign_lock_separates_pass_through_from_stop() {
        // #44 sign lock: v = 1000 px/s, a_parallel = -2500 px/s^2, gamma_os = 1.0 -> stopping dist = v^2/(2|a|) = 200 px.
        // At d = 60 px (intermediate card): beta = 2500*60 / 1e6 = 0.15 < 0.5 -> PASS-THROUGH!
        let beta_near = braking_sufficiency_ratio(-2500.0, 60.0, 1000.0, 25.0, 1.0);
        assert!(beta_near > 0.0 && beta_near < 0.35, "beta_near={beta_near}");
        // At d = 220 px (target card): beta = 2500*220 / 1e6 = 0.55 >= 0.5 -> STOPPING ENVELOPE!
        let beta_target = braking_sufficiency_ratio(-2500.0, 220.0, 1000.0, 25.0, 1.0);
        assert!(beta_target >= 0.50, "beta_target={beta_target}");
    }

    #[test]
    fn curved_sweep_with_high_gamma_k_does_not_trigger_braking_reward() {
        let cfg = PreheatConfig::default();
        let ht = HomingTracker::new();
        let target = Target { id: 1, bounds: Rect::new(300.0, 200.0, 200.0, 120.0), ..Default::default() };
        // Curved sweep: real curvature |kappa| = 0.004 & gamma_k = 0.92 (constant equi-affine gain, NOT terminal braking!).
        let kin_curve = KinematicState {
            pos: Vec2::new(150.0, 260.0),
            vel: Vec2::new(800.0, 0.0),
            speed: 800.0,
            a_parallel: -1500.0,
            kappa: 0.004,
            rho_brake: 0.68,
            gamma_k: 0.92,
            ..Default::default()
        };
        let ev_curve = ht.evaluate(&target, &kin_curve, false, &cfg);
        assert_eq!(ev_curve.log_tau, 0.0, "curved sweep should not emit braking tau reward");

        // Genuine terminal braking: gamma_k = 0.45 (< 0.72).
        let kin_brake = KinematicState { gamma_k: 0.45, ..kin_curve };
        let ev_brake = ht.evaluate(&target, &kin_brake, false, &cfg);
        assert!(ev_brake.log_tau > 0.5, "genuine braking should reward target: {}", ev_brake.log_tau);

        // Straight-line deceleration onset (kappa ~ 0, rho_brake = 0.95, gamma_k = 0.88): fires immediately (#55 fix #4)!
        let kin_straight = KinematicState { kappa: 0.0002, rho_brake: 0.95, gamma_k: 0.88, ..kin_curve };
        let ev_straight = ht.evaluate(&target, &kin_straight, false, &cfg);
        assert!(ev_straight.log_tau > 0.5, "straight braking onset should fire immediately: {}", ev_straight.log_tau);
    }
}
