//! Lazy stack-allocated `VisualForecast` export for the toggleable debug overlay (#37, #45).
//! Zero work is performed during `on_mouse_move` when the overlay is OFF!

use crate::config::{
    CardStatus, DeviceClass, Ellipse2D, ForecastCard, HudStats, Rect, Regime, SuppressReason, TargetId,
    TargetPosterior, Tier, Vec2, VisualForecast,
};
use crate::filter::{KinematicState, PointerFilter};

const STATUS_CAP: usize = 32;

#[derive(Clone, Copy, Debug, Default)]
struct CardStatusEntry {
    id: TargetId,
    status: CardStatus,
    updated_s: f64,
    active: bool,
}

/// Lightweight telemetry recorder for the optional bottom-left HUD & card badges.
#[derive(Clone, Debug)]
pub struct ForecastTelemetry {
    pub hits: u32,
    pub misses: u32,
    pub wasted: u32,
    pub saved_last_ms: u32,
    pub saved_total_ms: u64,
    pub held_bytes: usize,
    sparkline: [f32; 24],
    spark_head: usize,
    spark_len: usize,
    statuses: [CardStatusEntry; STATUS_CAP],
}

impl Default for ForecastTelemetry {
    fn default() -> Self {
        Self::new()
    }
}

impl ForecastTelemetry {
    pub fn new() -> Self {
        Self {
            hits: 0,
            misses: 0,
            wasted: 0,
            saved_last_ms: 0,
            saved_total_ms: 0,
            held_bytes: 0,
            sparkline: [0.0; 24],
            spark_head: 0,
            spark_len: 0,
            statuses: [CardStatusEntry::default(); STATUS_CAP],
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn set_status(&mut self, id: TargetId, status: CardStatus, now_s: f64) {
        let mut oldest_idx = 0usize;
        let mut oldest_t = f64::INFINITY;
        for (i, s) in self.statuses.iter_mut().enumerate() {
            if s.active && s.id == id {
                s.status = status;
                s.updated_s = now_s;
                return;
            }
            if !s.active {
                *s = CardStatusEntry { id, status, updated_s: now_s, active: true };
                return;
            }
            if s.updated_s < oldest_t {
                oldest_t = s.updated_s;
                oldest_idx = i;
            }
        }
        self.statuses[oldest_idx] = CardStatusEntry { id, status, updated_s: now_s, active: true };
    }

    pub fn status_of(&self, id: TargetId) -> CardStatus {
        for s in &self.statuses {
            if s.active && s.id == id {
                return s.status;
            }
        }
        CardStatus::Idle
    }

    pub fn record_click(&mut self, id: TargetId, was_preheated: bool, saved_ms: u32, now_s: f64) {
        if was_preheated {
            self.hits = self.hits.saturating_add(1);
            self.saved_last_ms = saved_ms;
            self.saved_total_ms = self.saved_total_ms.saturating_add(u64::from(saved_ms));
            self.set_status(id, CardStatus::HitSaved(saved_ms), now_s);
            self.push_spark(saved_ms as f32);
        } else {
            self.misses = self.misses.saturating_add(1);
            self.saved_last_ms = 0;
            self.push_spark(0.0);
        }
    }

    pub fn record_wasted(&mut self, id: TargetId, now_s: f64) {
        self.wasted = self.wasted.saturating_add(1);
        self.set_status(id, CardStatus::Wasted, now_s);
    }

    fn push_spark(&mut self, val: f32) {
        self.sparkline[self.spark_head] = val;
        self.spark_head = (self.spark_head + 1) % 24;
        if self.spark_len < 24 {
            self.spark_len += 1;
        }
    }

    fn copy_sparkline(&self, out: &mut [f32; 24]) -> usize {
        let len = self.spark_len;
        let start = if len < 24 { 0 } else { self.spark_head };
        for (i, slot) in out.iter_mut().take(len).enumerate() {
            *slot = self.sparkline[(start + i) % 24];
        }
        len
    }

    /// Lazily assemble a stack-allocated `VisualForecast` snapshot (called ONLY when overlay is ON).
    pub fn build_forecast(
        &self,
        filter: &PointerFilter,
        kin: &KinematicState,
        posteriors: &[TargetPosterior],
        target_bounds: &[(TargetId, Rect)],
        p_null: f64,
        regime: Regime,
        suppressed: Option<SuppressReason>,
        device: DeviceClass,
        wrist_kappa0: f64,
    ) -> VisualForecast {
        let mut vf = VisualForecast::default();
        vf.trail_len = filter.copy_trail(&mut vf.trail);

        // Compute posterior-weighted landing mean & closed-form 2D covariance ellipse over top cards.
        let mut w_sum = 0.0;
        let mut mean_x = 0.0;
        let mut mean_y = 0.0;
        let mut eta_mean = 0.0;

        for post in posteriors {
            if post.prob < 0.02 {
                continue;
            }
            if let Some((_, rect)) = target_bounds.iter().find(|(id, _)| *id == post.id) {
                let c = rect.center();
                w_sum += post.prob;
                mean_x += post.prob * c.x;
                mean_y += post.prob * c.y;
                eta_mean += post.prob * post.eta_s;
            }
        }

        if w_sum > 0.08 {
            mean_x /= w_sum;
            mean_y /= w_sum;
            eta_mean = (eta_mean / w_sum).clamp(0.06, 0.85);

            // Second moment covariance (between-card + within-card Gaussian width).
            let mut sxx = 0.0;
            let mut sxy = 0.0;
            let mut syy = 0.0;
            for post in posteriors {
                if post.prob < 0.02 {
                    continue;
                }
                if let Some((_, rect)) = target_bounds.iter().find(|(id, _)| *id == post.id) {
                    let w_norm = post.prob / w_sum;
                    let c = rect.center();
                    let dx = c.x - mean_x;
                    let dy = c.y - mean_y;
                    let sig_x = rect.w / 3.5;
                    let sig_y = rect.h / 3.5;
                    sxx += w_norm * (dx * dx + sig_x * sig_x);
                    sxy += w_norm * (dx * dy);
                    syy += w_norm * (dy * dy + sig_y * sig_y);
                }
            }
            vf.landing = Some(cov_to_ellipse(mean_x, mean_y, sxx, sxy, syy));

            // 8 curved forward waypoints along cubic-Hermite CV-bridge mean trajectory (`v_T = 0` at landing),
            // naturally compressing spacing under braking!
            let p0 = kin.pos;
            let v0 = kin.vel;
            let p1 = Vec2::new(mean_x, mean_y);
            let t_tot = eta_mean;
            for (step, slot) in vf.waypoints.iter_mut().enumerate() {
                let u = (step + 1) as f64 / 8.0;
                let u2 = u * u;
                let u3 = u2 * u;
                // Cubic Hermite basis with terminal velocity v1 = 0:
                // h00 = 2u^3 - 3u^2 + 1, h10 = u^3 - 2u^2 + u, h01 = -2u^3 + 3u^2
                let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
                let h10 = u3 - 2.0 * u2 + u;
                let h01 = -2.0 * u3 + 3.0 * u2;
                let mut pt = Vec2::new(
                    h00 * p0.x + h10 * (v0.x * t_tot) + h01 * p1.x,
                    h00 * p0.y + h10 * (v0.y * t_tot) + h01 * p1.y,
                );
                // Add subtle lateral wrist-arc curvature bow peaking at mid-flight `u(1-u)`.
                if kin.speed > 80.0 && wrist_kappa0.abs() > 1e-6 {
                    let nx = -kin.vel.y / kin.speed;
                    let ny = kin.vel.x / kin.speed;
                    let bow = (wrist_kappa0 * kin.speed * kin.speed * t_tot * t_tot * 0.125 * u * (1.0 - u))
                        .clamp(-30.0, 30.0);
                    pt.x += nx * bow;
                    pt.y += ny * bow;
                }
                *slot = pt;
            }
            vf.waypoints_len = 8;
        }

        // Populate top-8 forecast cards sorted by descending posterior probability (stack insertion sort).
        let mut top_indices = [0usize; 8];
        let mut top_len = 0usize;
        for (i, p) in posteriors.iter().enumerate() {
            if p.prob < 0.01 && p.active_tier == Tier::None {
                continue;
            }
            let mut pos_ins = top_len;
            while pos_ins > 0 && posteriors[top_indices[pos_ins - 1]].prob < p.prob {
                if pos_ins < 8 {
                    top_indices[pos_ins] = top_indices[pos_ins - 1];
                }
                pos_ins -= 1;
            }
            if pos_ins < 8 {
                top_indices[pos_ins] = i;
                if top_len < 8 {
                    top_len += 1;
                }
            }
        }
        for (slot_i, &idx) in top_indices[..top_len].iter().enumerate() {
            let p = posteriors[idx];
            if let Some((_, rect)) = target_bounds.iter().find(|(id, _)| *id == p.id) {
                let status = match self.status_of(p.id) {
                    CardStatus::Idle if p.active_tier >= Tier::T1Warm => CardStatus::Fetching,
                    other => other,
                };
                vf.cards[slot_i] = Some(ForecastCard {
                    id: p.id,
                    bounds: *rect,
                    prob: p.prob,
                    eta_s: p.eta_s,
                    tier: p.active_tier,
                    status,
                });
                vf.card_len += 1;
            }
        }

        let mut spark = [0.0f32; 24];
        let spark_len = self.copy_sparkline(&mut spark);
        vf.hud = HudStats {
            hits: self.hits,
            misses: self.misses,
            wasted: self.wasted,
            saved_last_ms: self.saved_last_ms,
            saved_total_ms: self.saved_total_ms,
            held_bytes: self.held_bytes,
            regime,
            suppressed,
            device,
            p_null,
            sparkline: spark,
            sparkline_len: spark_len,
        };
        vf
    }
}

/// Closed-form eigendecomposition of symmetric 2x2 covariance into a 1-sigma `Ellipse2D`.
fn cov_to_ellipse(cx: f64, cy: f64, sxx: f64, sxy: f64, syy: f64) -> Ellipse2D {
    let tr = (sxx + syy).max(2.0);
    let diff = sxx - syy;
    let disc = (diff * diff + 4.0 * sxy * sxy).sqrt();
    let lam1 = (0.5 * (tr + disc)).max(1.0);
    let lam2 = (0.5 * (tr - disc)).max(1.0);
    let angle = 0.5 * (2.0 * sxy).atan2(diff);
    Ellipse2D { cx, cy, semi_major: lam1.sqrt(), semi_minor: lam2.sqrt(), angle_rad: angle }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covariance_ellipse_eigendecomposition_is_exact() {
        let el = cov_to_ellipse(200.0, 150.0, 100.0, 0.0, 25.0);
        assert!((el.semi_major - 10.0).abs() < 1e-12);
        assert!((el.semi_minor - 5.0).abs() < 1e-12);
        assert!(el.angle_rad.abs() < 1e-12);
    }
}
