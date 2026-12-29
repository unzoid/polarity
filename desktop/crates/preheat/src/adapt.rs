//! Slot 4 — Strictly local, session-only, in-memory online calibrator (#44 fix #2).
//!
//! Combines ONE unified Bayesian mechanism (MacKay-moderated 7-DoF online Laplace conditional logit
//! with Kulhavý-Zarrop prior-resetting forgetting) + unsupervised kinematic scale/wrist-arc EWMA +
//! Srinath precision circuit breaker. Zero disk I/O, zero PII, zero heap allocations.

use crate::config::{ADAPT_DIM, PreheatConfig, sanitize};

const V_REF: f64 = 1000.0;
const FORGET_GAMMA: f64 = 0.985;
const SRINATH_WINDOW: usize = 20;

/// Session-local in-memory calibrator & Srinath precision circuit breaker.
#[derive(Clone, Debug)]
pub struct OnlineCalibrator {
    // Layer A — Unsupervised kinematic normalization & personal wrist-arc bias kappa_0(theta).
    v_scale: f64,
    t_scale: f64,
    /// `kappa_0(theta) = c0 + c1 * cos(theta) + s1 * sin(theta)` updated only on 0-flip clicks.
    wrist_c: [f64; 3],

    // Layer B — 7-DoF Online Laplace-EKF Conditional Logit anchored at prior (w0, lambda0).
    w_prior: [f64; ADAPT_DIM],
    lambda_prior_diag: [f64; ADAPT_DIM],
    w_mean: [f64; ADAPT_DIM],
    /// Symmetric 7x7 precision matrix `Lambda_n`.
    lambda: [[f64; ADAPT_DIM]; ADAPT_DIM],
    /// Cached inverse covariance `Sigma_n = Lambda_n^{-1}` for O(1) MacKay moderation on hot path.
    cov: [[f64; ADAPT_DIM]; ADAPT_DIM],

    // Srinath precision circuit breaker over rolling 20 T2 dispatches.
    t2_outcomes: [bool; SRINATH_WINDOW],
    t2_head: usize,
    t2_len: usize,
    consecutive_misses: u32,
    t2_boost_until_s: f64,
    t2_boost_duration_s: f64,
}

impl OnlineCalibrator {
    pub fn new(cfg: &PreheatConfig) -> Self {
        let w_prior = cfg.initial_weights;
        // Informative prior precision prevents cold-start wild swings without over-damping MacKay logits (#55 fix #5).
        let lambda_prior_diag = [12.0, 12.0, 14.0, 10.0, 10.0, 8.0, 10.0];
        let mut lambda = [[0.0; ADAPT_DIM]; ADAPT_DIM];
        let mut cov = [[0.0; ADAPT_DIM]; ADAPT_DIM];
        for i in 0..ADAPT_DIM {
            lambda[i][i] = lambda_prior_diag[i];
            cov[i][i] = 1.0 / lambda_prior_diag[i];
        }
        Self {
            v_scale: V_REF,
            t_scale: 0.35,
            wrist_c: [0.0; 3],
            w_prior,
            lambda_prior_diag,
            w_mean: w_prior,
            lambda,
            cov,
            t2_outcomes: [false; SRINATH_WINDOW],
            t2_head: 0,
            t2_len: 0,
            consecutive_misses: 0,
            t2_boost_until_s: f64::NEG_INFINITY,
            t2_boost_duration_s: 15.0,
        }
    }

    pub fn reset(&mut self, cfg: &PreheatConfig) {
        *self = Self::new(cfg);
    }

    #[inline]
    pub fn v_scale(&self) -> f64 {
        self.v_scale
    }

    #[inline]
    pub fn v_scale_ratio(&self) -> f64 {
        (self.v_scale / V_REF).clamp(0.45, 2.4)
    }

    #[inline]
    pub fn t_scale(&self) -> f64 {
        self.t_scale
    }

    #[inline]
    pub fn weights(&self) -> &[f64; ADAPT_DIM] {
        &self.w_mean
    }

    /// Learned directional wrist-arc curvature bias `kappa_0(theta)` in `rad/px`.
    #[inline]
    pub fn wrist_kappa0(&self, heading_x: f64, heading_y: f64) -> f64 {
        let k = self.wrist_c[0] + self.wrist_c[1] * heading_x + self.wrist_c[2] * heading_y;
        k.clamp(-0.004, 0.004)
    }

    /// Unsupervised swipe-level normalization update (converges in 3-5 swipes).
    pub fn observe_swipe(&mut self, peak_speed: f64, duration_s: f64, enabled: bool) {
        if !enabled {
            return;
        }
        if peak_speed > 200.0 && peak_speed < 6000.0 {
            let alpha = if peak_speed > self.v_scale { 0.14 } else { 0.04 };
            self.v_scale = ((1.0 - alpha) * self.v_scale + alpha * peak_speed).clamp(450.0, 2800.0);
        }
        if duration_s > 0.08 && duration_s < 1.5 {
            self.t_scale = (0.90 * self.t_scale + 0.10 * duration_s).clamp(0.15, 0.90);
        }
    }

    /// Update personal 3-float wrist-arc bias on clean 0-flip clicks (#28).
    pub fn observe_clean_click_arc(&mut self, heading_x: f64, heading_y: f64, mean_kappa: f64, enabled: bool) {
        if !enabled || !mean_kappa.is_finite() {
            return;
        }
        let target_k = mean_kappa.clamp(-0.004, 0.004);
        let pred = self.wrist_kappa0(heading_x, heading_y);
        let err = target_k - pred;
        let lr = 0.12;
        self.wrist_c[0] = (self.wrist_c[0] + lr * err).clamp(-0.003, 0.003);
        self.wrist_c[1] = (self.wrist_c[1] + lr * err * heading_x).clamp(-0.003, 0.003);
        self.wrist_c[2] = (self.wrist_c[2] + lr * err * heading_y).clamp(-0.003, 0.003);
    }

    /// Compute MacKay (1992) probit-moderated logit `z_tilde = (w . x) / sqrt(1 + (pi/8) x^T Sigma x)`.
    #[inline]
    pub fn moderated_logit(&self, x: &[f64; ADAPT_DIM], enabled: bool) -> f64 {
        let w = if enabled { &self.w_mean } else { &self.w_prior };
        let mut z = 0.0;
        for i in 0..ADAPT_DIM {
            z += w[i] * x[i];
        }
        if !enabled {
            return sanitize(z, -60.0, 60.0, 0.0);
        }
        // Quadratic variance x^T Sigma x
        let mut var = 0.0;
        for i in 0..ADAPT_DIM {
            let xi = x[i];
            if xi == 0.0 {
                continue;
            }
            let mut row_dot = 0.0;
            for j in 0..ADAPT_DIM {
                row_dot += self.cov[i][j] * x[j];
            }
            var += xi * row_dot;
        }
        let denom = (1.0 + (core::f64::consts::FRAC_PI_8) * var.max(0.0)).sqrt();
        sanitize(z / denom, -60.0, 60.0, 0.0)
    }

    /// Online 7-DoF Laplace-EKF conditional logit update with Kulhavý-Zarrop prior-resetting forgetting (#35).
    /// `features[0..n]` are `[x_null, x_1, ..., x_K]`, `probs[0..n]` are their softmax probabilities,
    /// and `chosen_idx` is `0` for an expired unclicked preheat (`y = 0`) or `1..n` for a clicked card.
    pub fn update_conditional_logit(
        &mut self,
        features: &[[f64; ADAPT_DIM]],
        probs: &[f64],
        chosen_idx: usize,
        enabled: bool,
    ) {
        if !enabled || features.is_empty() || chosen_idx >= features.len() || features.len() != probs.len() {
            return;
        }

        // Expected feature vector x_bar = sum_c p_c x_c
        let mut x_bar = [0.0f64; ADAPT_DIM];
        for (c, &p) in probs.iter().enumerate() {
            let x = &features[c];
            for i in 0..ADAPT_DIM {
                x_bar[i] += p * x[i];
            }
        }

        // Gradient g = x_bar - x_y
        let x_y = &features[chosen_idx];
        let mut g = [0.0f64; ADAPT_DIM];
        for i in 0..ADAPT_DIM {
            g[i] = x_bar[i] - x_y[i];
        }

        // Hessian H = sum_c p_c (x_c - x_bar)(x_c - x_bar)^T (globally convex PSD!)
        let mut h = [[0.0f64; ADAPT_DIM]; ADAPT_DIM];
        for (c, &p) in probs.iter().enumerate() {
            if p <= 1e-9 {
                continue;
            }
            let x = &features[c];
            let mut d = [0.0f64; ADAPT_DIM];
            for i in 0..ADAPT_DIM {
                d[i] = x[i] - x_bar[i];
            }
            for i in 0..ADAPT_DIM {
                for j in i..ADAPT_DIM {
                    h[i][j] += p * d[i] * d[j];
                }
            }
        }
        for i in 0..ADAPT_DIM {
            for j in 0..i {
                h[i][j] = h[j][i];
            }
        }

        // Kulhavý-Zarrop prior-resetting forgetting:
        // Lambda_pred = gamma * Lambda + (1 - gamma) * Lambda_0
        // eta_pred = gamma * Lambda * mu + (1 - gamma) * Lambda_0 * w_0
        let mut lam_pred = [[0.0f64; ADAPT_DIM]; ADAPT_DIM];
        let mut eta_pred = [0.0f64; ADAPT_DIM];
        for i in 0..ADAPT_DIM {
            let mut lam_mu_i = 0.0;
            for j in 0..ADAPT_DIM {
                lam_mu_i += self.lambda[i][j] * self.w_mean[j];
                lam_pred[i][j] = FORGET_GAMMA * self.lambda[i][j];
            }
            lam_pred[i][i] += (1.0 - FORGET_GAMMA) * self.lambda_prior_diag[i];
            eta_pred[i] = FORGET_GAMMA * lam_mu_i + (1.0 - FORGET_GAMMA) * self.lambda_prior_diag[i] * self.w_prior[i];
        }

        // Posterior precision Lambda_new = Lambda_pred + H
        let mut lam_new = [[0.0f64; ADAPT_DIM]; ADAPT_DIM];
        for i in 0..ADAPT_DIM {
            for j in 0..ADAPT_DIM {
                lam_new[i][j] = lam_pred[i][j] + h[i][j];
            }
            lam_new[i][i] += 1e-6;
        }

        // Solve mu_pred = Lambda_pred^{-1} eta_pred, then Newton step mu_new = mu_pred - Lambda_new^{-1} g
        let Some(chol_pred) = cholesky7(&lam_pred) else {
            return;
        };
        let mu_pred = chol_solve7(&chol_pred, &eta_pred);
        let Some(chol_new) = cholesky7(&lam_new) else {
            return;
        };
        let step = chol_solve7(&chol_new, &g);

        // Update mean with safe physical bounds so weights never invert sign or explode.
        let lo = [0.25, 0.0, 0.0, 0.1, 0.1, -2.5, 0.0];
        let hi = [2.5, 2.0, 1.5, 2.5, 2.2, 3.0, 2.0];
        let mut new_mean = [0.0f64; ADAPT_DIM];
        for i in 0..ADAPT_DIM {
            // Damped step (0.5) for rock-solid convergence.
            let candidate = mu_pred[i] - 0.5 * step[i];
            new_mean[i] = sanitize(candidate, lo[i], hi[i], self.w_mean[i]);
        }

        // Invert Lambda_new -> cov_new via 7 solves against unit basis vectors.
        let mut cov_new = [[0.0f64; ADAPT_DIM]; ADAPT_DIM];
        for col in 0..ADAPT_DIM {
            let mut e = [0.0f64; ADAPT_DIM];
            e[col] = 1.0;
            let inv_col = chol_solve7(&chol_new, &e);
            for row in 0..ADAPT_DIM {
                cov_new[row][col] = inv_col[row];
            }
        }

        self.w_mean = new_mean;
        self.lambda = lam_new;
        self.cov = cov_new;
    }

    /// Record a T2 dispatch outcome (`hit == true` if clicked, `false` if wasted/expired)
    /// for the Srinath precision circuit breaker.
    pub fn record_t2_outcome(&mut self, hit: bool, now_s: f64) {
        self.t2_outcomes[self.t2_head] = hit;
        self.t2_head = (self.t2_head + 1) % SRINATH_WINDOW;
        if self.t2_len < SRINATH_WINDOW {
            self.t2_len += 1;
        }
        if hit {
            self.consecutive_misses = 0;
            if now_s >= self.t2_boost_until_s {
                self.t2_boost_duration_s = 15.0;
            }
        } else {
            self.consecutive_misses = self.consecutive_misses.saturating_add(1);
            let hits = self.t2_outcomes[..self.t2_len].iter().filter(|&&h| h).count();
            let low_prec = self.t2_len >= 5 && (hits as f64 / self.t2_len as f64) < 0.20;
            if low_prec || self.consecutive_misses >= 5 {
                self.t2_boost_until_s = now_s + self.t2_boost_duration_s;
                self.t2_boost_duration_s = (self.t2_boost_duration_s * 2.0).min(60.0);
            }
        }
    }

    /// Current effective Tier-2 threshold and cooldown multiplier under Srinath circuit breaker.
    #[inline]
    pub fn srinath_t2_adjust(&self, base_t2_on: f64, now_s: f64) -> (f64, f64) {
        if now_s < self.t2_boost_until_s { ((base_t2_on + 0.12).min(0.88), 2.0) } else { (base_t2_on, 1.0) }
    }
}

/// Lower-triangular Cholesky decomposition `A = L L^T` for symmetric positive-definite `7x7` matrix.
fn cholesky7(a: &[[f64; ADAPT_DIM]; ADAPT_DIM]) -> Option<[[f64; ADAPT_DIM]; ADAPT_DIM]> {
    let mut l = [[0.0f64; ADAPT_DIM]; ADAPT_DIM];
    for i in 0..ADAPT_DIM {
        for j in 0..=i {
            let mut sum = a[i][j];
            for k in 0..j {
                sum -= l[i][k] * l[j][k];
            }
            if i == j {
                if sum <= 1e-12 || !sum.is_finite() {
                    return None;
                }
                l[i][j] = sum.sqrt();
            } else {
                l[i][j] = sum / l[j][j];
            }
        }
    }
    Some(l)
}

/// Solve `(L L^T) x = b` via forward + backward substitution.
fn chol_solve7(l: &[[f64; ADAPT_DIM]; ADAPT_DIM], b: &[f64; ADAPT_DIM]) -> [f64; ADAPT_DIM] {
    let mut y = [0.0f64; ADAPT_DIM];
    for i in 0..ADAPT_DIM {
        let mut sum = b[i];
        for k in 0..i {
            sum -= l[i][k] * y[k];
        }
        y[i] = sum / l[i][i];
    }
    let mut x = [0.0f64; ADAPT_DIM];
    for i in (0..ADAPT_DIM).rev() {
        let mut sum = y[i];
        for k in (i + 1)..ADAPT_DIM {
            sum -= l[k][i] * x[k];
        }
        x[i] = sum / l[i][i];
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mackay_moderation_damps_uncertain_logits_and_stays_bounded() {
        let cfg = PreheatConfig::default();
        let cal = OnlineCalibrator::new(&cfg);
        let x = [2.0, 1.0, 0.5, 0.0, 0.0, 0.0, 0.0];
        let raw = cal.moderated_logit(&x, false);
        let mod_z = cal.moderated_logit(&x, true);
        assert!(mod_z.abs() < raw.abs(), "MacKay moderation should shrink cold-start confidence");
        assert!(mod_z.is_finite());
    }

    #[test]
    fn srinath_breaker_raises_t2_threshold_after_five_misses() {
        let cfg = PreheatConfig::default();
        let mut cal = OnlineCalibrator::new(&cfg);
        for i in 0..5 {
            cal.record_t2_outcome(false, 10.0 + i as f64);
        }
        let (th, mult) = cal.srinath_t2_adjust(cfg.t2_prob_on, 15.0);
        assert!((th - (cfg.t2_prob_on + 0.12).min(0.88)).abs() < 1e-9);
        assert_eq!(mult, 2.0);
    }

    #[test]
    fn laplace_update_shifts_null_bias_on_expired_preheat() {
        let cfg = PreheatConfig::default();
        let mut cal = OnlineCalibrator::new(&cfg);
        let b0_before = cal.weights()[5];
        let feats = [
            [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0], // Null
            [2.0, 0.5, 0.3, 0.0, 0.0, 0.0, 0.0], // Unclicked card
        ];
        let probs = [0.20, 0.80];
        cal.update_conditional_logit(&feats, &probs, 0, true);
        assert!(cal.weights()[5] > b0_before, "expired preheat should increase null bias b_0");
    }
}
