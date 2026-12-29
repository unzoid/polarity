//! Slot 3a — Destination-Conditioned Stochastic Bridging Processes (`Theorem A` Single-KF CV-BD
//! and optional `Theorem B` Critically-Damped ERV-BD) with matched unbridged `H0_free` and
//! resting damped IOU `H0_rest`, heterogeneous `(card_w, card_h)` bucketing, and exact
//! tail-safe `log_normal_interval` Mills ratio (#41, #44, #45).

use crate::config::{
    DeviceClass, HORIZON_COUNT, PreheatConfig, Rect, Target, Vec2, logsumexp_slice, logsumexp2, sanitize,
};
use crate::filter::KinematicState;

const SQRT_2: f64 = core::f64::consts::SQRT_2;
const LN_2PI: f64 = 1.837_877_066_409_345_3;
const MAX_SIZE_BUCKETS: usize = 8;

/// Symmetric 2x2 matrix `[m00, m01, m11]`.
#[derive(Clone, Copy, Debug, Default)]
struct Mat2 {
    a00: f64,
    a01: f64,
    a11: f64,
}

impl Mat2 {
    #[inline]
    fn det(self) -> f64 {
        self.a00 * self.a11 - self.a01 * self.a01
    }

    #[inline]
    fn inv(self) -> Option<Self> {
        let d = self.det();
        if d <= 1e-18 || !d.is_finite() {
            return None;
        }
        let inv_d = 1.0 / d;
        Some(Self { a00: self.a11 * inv_d, a01: -self.a01 * inv_d, a11: self.a00 * inv_d })
    }

    #[inline]
    fn mul_vec(self, v: [f64; 2]) -> [f64; 2] {
        [self.a00 * v[0] + self.a01 * v[1], self.a01 * v[0] + self.a11 * v[1]]
    }

    #[inline]
    fn quad_form(self, v: [f64; 2]) -> f64 {
        self.a00 * v[0] * v[0] + 2.0 * self.a01 * v[0] * v[1] + self.a11 * v[1] * v[1]
    }

    /// Enforce symmetry & non-negative eigenvalues (guards `eig_min ~ -1e-22` at `n = 1`).
    #[inline]
    fn clamp_psd(self) -> Self {
        let a00 = self.a00.max(0.0);
        let a11 = self.a11.max(0.0);
        let max_off = (a00 * a11).sqrt();
        let a01 = self.a01.clamp(-max_off, max_off);
        Self { a00, a01, a11 }
    }
}

/// 1D unconditioned 2-state Kalman Filter (position, velocity) for CV or damped IOU dynamics.
#[derive(Clone, Copy, Debug)]
struct AxisKf2 {
    mu: [f64; 2],
    p: Mat2,
    mu0: [f64; 2],
    p0: Mat2,
    log_lik: f64,
    n_obs: u32,
}

impl AxisKf2 {
    fn new(pos0: f64, sigma_v0: f64, r_obs: f64) -> Self {
        let mu0 = [pos0, 0.0];
        let p0 = Mat2 { a00: r_obs.max(0.25), a01: 0.0, a11: sigma_v0 * sigma_v0 };
        Self { mu: mu0, p: p0, mu0, p0, log_lik: 0.0, n_obs: 0 }
    }

    /// Propagate and observe `y` under Constant-Velocity dynamics (`F = [[1, h], [0, 1]]`).
    fn step_cv(&mut self, y: f64, h: f64, sigma: f64, r_obs: f64) {
        let h = h.max(0.0);
        let q_scale = sigma * sigma;
        let q00 = q_scale * (h * h * h) / 3.0;
        let q01 = q_scale * (h * h) / 2.0;
        let q11 = q_scale * h;

        let mu_p = [self.mu[0] + h * self.mu[1], self.mu[1]];
        let p00 = self.p.a00 + 2.0 * h * self.p.a01 + h * h * self.p.a11 + q00;
        let p01 = self.p.a01 + h * self.p.a11 + q01;
        let p11 = self.p.a11 + q11;

        self.observe(y, mu_p, Mat2 { a00: p00, a01: p01, a11: p11 }, r_obs);
    }

    /// Propagate and observe `y` under velocity-damped IOU dynamics (`rho > 0`).
    fn step_iou(&mut self, y: f64, h: f64, rho: f64, sigma: f64, r_obs: f64) {
        let h = h.max(0.0);
        let e = (-rho * h).exp();
        let f01 = if rho * h < 1e-5 { h * (1.0 - 0.5 * rho * h) } else { (1.0 - e) / rho };
        let f11 = e;

        let e2 = e * e;
        let q_scale = sigma * sigma;
        let (q00, q01, q11) = if rho * h < 1e-4 {
            (q_scale * (h * h * h) / 3.0, q_scale * (h * h) / 2.0, q_scale * h)
        } else {
            let inv_r = 1.0 / rho;
            let inv_r2 = inv_r * inv_r;
            let q00 = q_scale * inv_r2 * (h - 2.0 * (1.0 - e) * inv_r + (1.0 - e2) * 0.5 * inv_r);
            let q01 = q_scale * 0.5 * inv_r2 * (1.0 - e) * (1.0 - e);
            let q11 = q_scale * 0.5 * inv_r * (1.0 - e2);
            (q00.max(0.0), q01, q11.max(0.0))
        };

        let mu_p = [self.mu[0] + f01 * self.mu[1], f11 * self.mu[1]];
        let p00 = self.p.a00 + 2.0 * f01 * self.p.a01 + f01 * f01 * self.p.a11 + q00;
        let p01 = f11 * (self.p.a01 + f01 * self.p.a11) + q01;
        let p11 = f11 * f11 * self.p.a11 + q11;

        self.observe(y, mu_p, Mat2 { a00: p00, a01: p01, a11: p11 }, r_obs);
    }

    #[inline]
    fn observe(&mut self, y: f64, mu_p: [f64; 2], p_p: Mat2, r_obs: f64) {
        let s = (p_p.a00 + r_obs).max(1e-9);
        let innov = y - mu_p[0];
        let k0 = p_p.a00 / s;
        let k1 = p_p.a01 / s;
        self.mu = [mu_p[0] + k0 * innov, mu_p[1] + k1 * innov];
        // Joseph-like stable symmetric update: P = (I - K H) P_p
        self.p = Mat2 {
            a00: (p_p.a00 - k0 * p_p.a00).max(1e-9),
            a01: p_p.a01 - k0 * p_p.a01,
            a11: (p_p.a11 - k1 * p_p.a01).max(1e-9),
        };
        self.log_lik += -0.5 * (LN_2PI + s.ln() + (innov * innov) / s);
        self.n_obs = self.n_obs.saturating_add(1);
    }

    /// Propagate current filtered state forward by `rem` under CV dynamics.
    #[inline]
    fn predict_cv(mu: [f64; 2], p: Mat2, rem: f64, sigma: f64) -> ([f64; 2], Mat2) {
        let h = rem.max(1e-4);
        let q_scale = sigma * sigma;
        let q00 = q_scale * (h * h * h) / 3.0;
        let q01 = q_scale * (h * h) / 2.0;
        let q11 = q_scale * h;
        let mu_t = [mu[0] + h * mu[1], mu[1]];
        let p_t =
            Mat2 { a00: p.a00 + 2.0 * h * p.a01 + h * h * p.a11 + q00, a01: p.a01 + h * p.a11 + q01, a11: p.a11 + q11 };
        (mu_t, p_t)
    }
}

/// Precomputed quadratic log-BF coefficients `A * p^2 + B * p + C` for one axis, horizon, and size bucket.
#[derive(Clone, Copy, Debug, Default)]
struct QuadCoeffs {
    a: f64,
    b: f64,
    c: f64,
    valid: bool,
}

impl QuadCoeffs {
    #[inline]
    fn eval(self, center: f64) -> f64 {
        if !self.valid {
            return f64::NEG_INFINITY;
        }
        self.a * center * center + self.b * center + self.c
    }
}

/// Bucket for unique `(card_w, card_h)` dimensions (#44 fix for Polarity's Hero/Shelf/Sheet/Calendar mix).
#[derive(Clone, Copy, Debug, Default)]
struct SizeBucket {
    w_q: i32,
    h_q: i32,
    sigma_wx: f64,
    sigma_wy: f64,
    quad_x: [QuadCoeffs; HORIZON_COUNT],
    quad_y: [QuadCoeffs; HORIZON_COUNT],
}

/// Critically-damped ERV-BD 1D relative-coordinate superposition filter (Theorem B, #41).
/// Runs 1 symmetric 4x4 covariance filter + 2 mean basis vectors per horizon (`Z^(0)`, `Z^(1)`).
#[derive(Clone, Copy, Debug)]
struct ErvHorizonFilter {
    /// Augmented state `[x_t, v_t, x_T, v_T]` basis 0 (observing `y_k`).
    z0: [f64; 4],
    /// Augmented state basis 1 (observing `-1`, multiplied by destination `p_d`).
    z1: [f64; 4],
    /// Symmetric 4x4 covariance matrix stored row-major.
    cov: [[f64; 4]; 4],
    /// Accumulated PED quadratic log-likelihood terms:
    /// `log p(y_{1:n} | p_d, T_j) = l0 - 0.5 * (s00 + 2 * p_d * s01 + p_d^2 * s11)`.
    l0: f64,
    s00: f64,
    s01: f64,
    s11: f64,
    active: bool,
}

impl Default for ErvHorizonFilter {
    fn default() -> Self {
        Self::new(0.0, 2000.0, 80.0, 50.0, 1.0)
    }
}

impl ErvHorizonFilter {
    fn new(pos0: f64, sigma_v0: f64, sigma_w: f64, sigma_vt: f64, r_obs: f64) -> Self {
        let mut cov = [[0.0; 4]; 4];
        cov[0][0] = r_obs.max(0.25);
        cov[1][1] = sigma_v0 * sigma_v0;
        cov[2][2] = sigma_w * sigma_w;
        cov[3][3] = sigma_vt * sigma_vt;
        Self {
            z0: [pos0, 0.0, 0.0, 0.0],
            z1: [-1.0, 0.0, 0.0, 0.0],
            cov,
            l0: 0.0,
            s00: 0.0,
            s01: 0.0,
            s11: 0.0,
            active: true,
        }
    }

    /// Exact critically-damped ERV `(F(h), Q(h))` with natural frequency `omega` (#41 Sec 1A.2).
    fn erv_fq(h: f64, omega: f64, sigma: f64) -> ([[f64; 2]; 2], Mat2) {
        let h = h.max(1e-5);
        let w = omega.max(0.1);
        let wh = w * h;
        let e = (-wh).exp();
        let f = [[e * (1.0 + wh), e * h], [-e * w * w * h, e * (1.0 - wh)]];
        let q_scale = sigma * sigma;
        let e2 = e * e;
        let (q00, q01, q11) = if wh < 1e-3 {
            (q_scale * (h * h * h) / 3.0, q_scale * (h * h) / 2.0, q_scale * h)
        } else {
            let w3 = w * w * w;
            let q00 = q_scale * (1.0 - e2 * (1.0 + 2.0 * wh + 2.0 * wh * wh)) / (4.0 * w3);
            let q01 = q_scale * 0.5 * h * h * e2;
            let q11 = q_scale * (1.0 - e2 * (1.0 - 2.0 * wh + 2.0 * wh * wh)) / (4.0 * w);
            (q00.max(1e-12), q01, q11.max(1e-12))
        };
        (f, Mat2 { a00: q00, a01: q01, a11: q11 })
    }

    /// Singularity-free Woodbury bridge transition step (`#41 Sec 1B`) + linear superposition KF update.
    fn step(&mut self, y: f64, dt: f64, rem_before: f64, omega: f64, sigma: f64, r_obs: f64) {
        if !self.active || rem_before <= dt + 1e-3 {
            self.active = false;
            return;
        }
        let h = dt.max(1e-5);
        let rem_after = (rem_before - h).max(1e-4);

        let (fh, qh) = Self::erv_fq(h, omega, sigma);
        let (fx, _qx) = Self::erv_fq(rem_after, omega, sigma);
        let (ftot, qtot) = Self::erv_fq(rem_before, omega, sigma);

        let Some(qtot_inv) = qtot.inv() else {
            self.active = false;
            return;
        };

        // K_br = Q_h F_x^T Q_tot^{-1}
        let qh_fxt = mat2_mul_sym_trans(qh, fx);
        let k_br = mat2_mul_gen_sym(qh_fxt, qtot_inv);

        // H_1 = F_h - K_br F_tot, H_2 = K_br
        let k_ftot = mat2_mul(k_br, ftot);
        let h1 =
            [[fh[0][0] - k_ftot[0][0], fh[0][1] - k_ftot[0][1]], [fh[1][0] - k_ftot[1][0], fh[1][1] - k_ftot[1][1]]];
        let h2 = k_br;

        // C_t = Q_h - K_br F_x Q_h
        let k_fx = mat2_mul(k_br, fx);
        let k_fx_qh = mat2_mul_gen_sym(k_fx, qh);
        let ct = Mat2 {
            a00: (qh.a00 - k_fx_qh[0][0]).max(1e-10),
            a01: 0.5 * ((qh.a01 - k_fx_qh[0][1]) + (qh.a01 - k_fx_qh[1][0])),
            a11: (qh.a11 - k_fx_qh[1][1]).max(1e-10),
        }
        .clamp_psd();

        // Build 4x4 transition A = [[H1, H2], [0, I]]
        let mut a = [[0.0f64; 4]; 4];
        a[0][0] = h1[0][0];
        a[0][1] = h1[0][1];
        a[0][2] = h2[0][0];
        a[0][3] = h2[0][1];
        a[1][0] = h1[1][0];
        a[1][1] = h1[1][1];
        a[1][2] = h2[1][0];
        a[1][3] = h2[1][1];
        a[2][2] = 1.0;
        a[3][3] = 1.0;

        // Predict basis vectors z0, z1.
        let z0_p = mat4_mul_vec(&a, &self.z0);
        let z1_p = mat4_mul_vec(&a, &self.z1);

        // Predict 4x4 covariance: P_p = A P A^T + diag(C_t, 0).
        let mut ap = [[0.0f64; 4]; 4];
        for i in 0..4 {
            for j in 0..4 {
                ap[i][j] = a[i][0] * self.cov[0][j]
                    + a[i][1] * self.cov[1][j]
                    + a[i][2] * self.cov[2][j]
                    + a[i][3] * self.cov[3][j];
            }
        }
        let mut p_p = [[0.0f64; 4]; 4];
        for i in 0..4 {
            for j in 0..4 {
                p_p[i][j] = ap[i][0] * a[j][0] + ap[i][1] * a[j][1] + ap[i][2] * a[j][2] + ap[i][3] * a[j][3];
            }
        }
        p_p[0][0] += ct.a00;
        p_p[0][1] += ct.a01;
        p_p[1][0] += ct.a01;
        p_p[1][1] += ct.a11;

        // Observe index 0: S = P_p[0][0] + R_obs.
        let s = (p_p[0][0] + r_obs).max(1e-9);
        let inv_s = 1.0 / s;
        let e0 = y - z0_p[0];
        let e1 = -1.0 - z1_p[0];
        self.l0 += -0.5 * (LN_2PI + s.ln());
        self.s00 += e0 * e0 * inv_s;
        self.s01 += e0 * e1 * inv_s;
        self.s11 += e1 * e1 * inv_s;

        let k = [p_p[0][0] * inv_s, p_p[1][0] * inv_s, p_p[2][0] * inv_s, p_p[3][0] * inv_s];
        for i in 0..4 {
            self.z0[i] = z0_p[i] + k[i] * e0;
            self.z1[i] = z1_p[i] + k[i] * e1;
        }
        for i in 0..4 {
            for j in 0..4 {
                self.cov[i][j] = p_p[i][j] - k[i] * p_p[0][j];
            }
        }
        // Symmetrize & clamp diagonals.
        for i in 0..4 {
            self.cov[i][i] = self.cov[i][i].max(1e-9);
            for j in (i + 1)..4 {
                let avg = 0.5 * (self.cov[i][j] + self.cov[j][i]);
                self.cov[i][j] = avg;
                self.cov[j][i] = avg;
            }
        }
    }

    #[inline]
    fn eval_log_lik(&self, center: f64) -> f64 {
        if !self.active {
            return f64::NEG_INFINITY;
        }
        self.l0 - 0.5 * (self.s00 + 2.0 * center * self.s01 + center * center * self.s11)
    }
}

#[inline]
fn mat2_mul(a: [[f64; 2]; 2], b: [[f64; 2]; 2]) -> [[f64; 2]; 2] {
    [
        [a[0][0] * b[0][0] + a[0][1] * b[1][0], a[0][0] * b[0][1] + a[0][1] * b[1][1]],
        [a[1][0] * b[0][0] + a[1][1] * b[1][0], a[1][0] * b[0][1] + a[1][1] * b[1][1]],
    ]
}

#[inline]
fn mat2_mul_sym_trans(q: Mat2, f: [[f64; 2]; 2]) -> [[f64; 2]; 2] {
    [
        [q.a00 * f[0][0] + q.a01 * f[0][1], q.a00 * f[1][0] + q.a01 * f[1][1]],
        [q.a01 * f[0][0] + q.a11 * f[0][1], q.a01 * f[1][0] + q.a11 * f[1][1]],
    ]
}

#[inline]
fn mat2_mul_gen_sym(a: [[f64; 2]; 2], q: Mat2) -> [[f64; 2]; 2] {
    [
        [a[0][0] * q.a00 + a[0][1] * q.a01, a[0][0] * q.a01 + a[0][1] * q.a11],
        [a[1][0] * q.a00 + a[1][1] * q.a01, a[1][0] * q.a01 + a[1][1] * q.a11],
    ]
}

#[inline]
fn mat4_mul_vec(a: &[[f64; 4]; 4], v: &[f64; 4]) -> [f64; 4] {
    [
        a[0][0] * v[0] + a[0][1] * v[1] + a[0][2] * v[2] + a[0][3] * v[3],
        a[1][0] * v[0] + a[1][1] * v[1] + a[1][2] * v[2] + a[1][3] * v[3],
        a[2][0] * v[0] + a[2][1] * v[1] + a[2][2] * v[2] + a[2][3] * v[3],
        a[3][0] * v[0] + a[3][1] * v[1] + a[3][2] * v[2] + a[3][3] * v[3],
    ]
}

/// Per-target result returned by Slot 3a bridging evaluation.
#[derive(Clone, Copy, Debug, Default)]
pub struct BridgeTargetEval {
    /// Marginalized log Bayes factor `log(p_B(y | D_k) / p_free(y))`.
    pub log_bf: f64,
    /// Expected remaining arrival time `E[tau_rem | D_k, y]` in seconds.
    pub eta_s: f64,
    /// Normalized posterior weights over active horizons `HORIZON_COUNT`.
    pub horizon_weights: [f64; HORIZON_COUNT],
    /// Remaining times `T_j - t_n` for each horizon (`<= 0` if expired).
    pub horizon_rem_s: [f64; HORIZON_COUNT],
}

impl BridgeTargetEval {
    /// Survival probability `S_k(u) = P(tau_rem > u | D_k, y)`.
    #[inline]
    pub fn survival(&self, u_s: f64) -> f64 {
        let mut s = 0.0;
        for j in 0..HORIZON_COUNT {
            if self.horizon_rem_s[j] > u_s {
                s += self.horizon_weights[j];
            }
        }
        s.clamp(0.0, 1.0)
    }

    /// Horizon CDF `F_{tau_k}(u) = 1 - S_k(u) = P(tau_rem <= u | D_k, y)`.
    #[inline]
    pub fn cdf(&self, u_s: f64) -> f64 {
        (1.0 - self.survival(u_s)).clamp(0.0, 1.0)
    }
}

/// Complete Slot 3a Bridging Engine (Theorem A default + Theorem B toggleable).
#[derive(Clone, Debug)]
pub struct BridgeEngine {
    onset_s: f64,
    onset_pos: Vec2,
    last_s: f64,
    initialized: bool,
    rest_high_since_s: Option<f64>,

    // Theorem A: 1 unconditioned CV-KF per axis + 1 resting damped IOU-KF per axis.
    cv_x: AxisKf2,
    cv_y: AxisKf2,
    rest_x: AxisKf2,
    rest_y: AxisKf2,

    // Theorem B: O(q) relative-coordinate ERV-BD filters per axis.
    erv_x: [ErvHorizonFilter; HORIZON_COUNT],
    erv_y: [ErvHorizonFilter; HORIZON_COUNT],

    // Size buckets built per scoring call (stack-only, zero heap alloc).
    buckets: [SizeBucket; MAX_SIZE_BUCKETS],
    bucket_len: usize,

    // Cached current-step diagnostics for null hypothesis and forecast.
    pub log_lik_free: f64,
    pub log_lik_rest: f64,
    pub active_horizons: usize,
    pub effective_sigma_cv: f64,
}

impl Default for BridgeEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl BridgeEngine {
    pub fn new() -> Self {
        Self {
            onset_s: 0.0,
            onset_pos: Vec2::ZERO,
            last_s: 0.0,
            initialized: false,
            rest_high_since_s: None,
            cv_x: AxisKf2::new(0.0, 2000.0, 1.0),
            cv_y: AxisKf2::new(0.0, 2000.0, 1.0),
            rest_x: AxisKf2::new(0.0, 20.0, 1.0),
            rest_y: AxisKf2::new(0.0, 20.0, 1.0),
            erv_x: [ErvHorizonFilter::default(); HORIZON_COUNT],
            erv_y: [ErvHorizonFilter::default(); HORIZON_COUNT],
            buckets: [SizeBucket::default(); MAX_SIZE_BUCKETS],
            bucket_len: 0,
            log_lik_free: 0.0,
            log_lik_rest: 0.0,
            active_horizons: HORIZON_COUNT,
            effective_sigma_cv: 2200.0,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Re-anchor onset `t_0 <- now_s` and re-initialize the KFs at `pos`.
    pub fn reanchor(&mut self, pos: Vec2, now_s: f64, device: DeviceClass, cfg: &PreheatConfig) {
        let r_obs = obs_variance(device, cfg);
        self.onset_s = now_s;
        self.onset_pos = pos;
        self.last_s = now_s;
        self.initialized = true;
        self.rest_high_since_s = None;
        self.cv_x = AxisKf2::new(pos.x, cfg.sigma_v0_free, r_obs);
        self.cv_y = AxisKf2::new(pos.y, cfg.sigma_v0_free, r_obs);
        self.rest_x = AxisKf2::new(pos.x, cfg.sigma_v0_rest, r_obs);
        self.rest_y = AxisKf2::new(pos.y, cfg.sigma_v0_rest, r_obs);
        for j in 0..HORIZON_COUNT {
            self.erv_x[j] = ErvHorizonFilter::new(pos.x, cfg.sigma_v0_free, 285.0 / 3.5, cfg.sigma_v_term, r_obs);
            self.erv_y[j] = ErvHorizonFilter::new(pos.y, cfg.sigma_v0_free, 160.0 / 3.5, cfg.sigma_v_term, r_obs);
        }
        self.log_lik_free = 0.0;
        self.log_lik_rest = 0.0;
        self.active_horizons = HORIZON_COUNT;
    }

    /// Advance the unconditioned KFs with the latest observation.
    pub fn ingest(&mut self, kin: &KinematicState, v_scale_ratio: f64, wrist_kappa0: f64, cfg: &PreheatConfig) {
        if kin.coalesced {
            return;
        }
        let elapsed_since_onset = kin.now_s - self.onset_s;
        let max_h = cfg.horizon_grid_s[HORIZON_COUNT - 1];
        let expired_all = self.initialized && elapsed_since_onset >= max_h - 0.001;

        if !self.initialized || kin.stroke_reset || kin.inflection_triggered || expired_all {
            self.reanchor(kin.pos, kin.now_s, kin.device, cfg);
            return;
        }

        let dt = (kin.now_s - self.last_s).clamp(1e-5, 0.25);
        self.last_s = kin.now_s;
        let r_obs = obs_variance(kin.device, cfg);
        let sigma_cv = cfg.sigma_cv * v_scale_ratio.clamp(0.4, 2.5);
        self.effective_sigma_cv = sigma_cv;

        // Optional wrist-arc bias compensation (#28): remove small learned biological lateral drift
        // when stroke curvature sign is stable.
        let mut obs = kin.pos;
        if cfg.flags.use_wrist_arc_comp && kin.speed > 120.0 && kin.kappa * kin.mean_kappa_stroke > 0.0 {
            let speed = kin.speed;
            let nx = -kin.vel.y / speed;
            let ny = kin.vel.x / speed;
            let a_bio = (wrist_kappa0 * speed * speed).clamp(-1200.0, 1200.0);
            let corr = 0.5 * a_bio * dt * dt;
            obs.x -= nx * corr;
            obs.y -= ny * corr;
        }

        // Advance Theorem A unconditioned CV-KF and resting damped IOU-KF.
        self.cv_x.step_cv(obs.x, dt, sigma_cv, r_obs);
        self.cv_y.step_cv(obs.y, dt, sigma_cv, r_obs);
        self.rest_x.step_iou(obs.x, dt, cfg.rho_rest, cfg.sigma_rest, r_obs);
        self.rest_y.step_iou(obs.y, dt, cfg.rho_rest, cfg.sigma_rest, r_obs);

        self.log_lik_free = self.cv_x.log_lik + self.cv_y.log_lik;
        self.log_lik_rest = self.rest_x.log_lik + self.rest_y.log_lik;

        // Optionally advance Theorem B ERV-BD relative-coordinate filters.
        if cfg.flags.use_erv_bridge {
            let elapsed_before = (kin.now_s - dt) - self.onset_s;
            for j in 0..HORIZON_COUNT {
                let rem_before = cfg.horizon_grid_s[j] - elapsed_before;
                self.erv_x[j].step(obs.x, dt, rem_before, cfg.erv_omega, sigma_cv, r_obs);
                self.erv_y[j].step(obs.y, dt, rem_before, cfg.erv_omega, sigma_cv, r_obs);
            }
        }

        // Count active horizons; check resting-null reset (> 80 ms at P(H0_rest) > 0.95).
        let elapsed = kin.now_s - self.onset_s;
        let mut active = 0usize;
        for &tau_j in &cfg.horizon_grid_s {
            if elapsed < tau_j - 0.001 {
                active += 1;
            }
        }
        self.active_horizons = active;

        // #55/#58 fix: do NOT re-anchor while a real stroke (`reach_disp >= 14 px`) is decelerating/dwelling inside a card!
        // Only re-anchor on resting-null when truly parked (`dt_still_s > 0.40 || reach_disp < 14.0`).
        let diff_rest = (self.log_lik_rest - self.log_lik_free).clamp(-50.0, 50.0);
        let p_rest_vs_free = 1.0 / (1.0 + (-diff_rest).exp());
        if p_rest_vs_free > 0.95 && kin.speed < 35.0 && (kin.dt_still_s > 0.40 || kin.reach_disp < 14.0) {
            let since = *self.rest_high_since_s.get_or_insert(kin.now_s);
            if kin.now_s - since > 0.080 {
                self.reanchor(kin.pos, kin.now_s, kin.device, cfg);
            }
        } else {
            self.rest_high_since_s = None;
        }
    }

    /// Polling-rate-normalized and displacement-attenuated log-evidence contrast `H0_rest vs H0_free` (#55 fix #3).
    /// Prevents 1000 Hz sample-count accumulation or arrival braking from crushing the goal card posterior.
    #[inline]
    pub fn rest_vs_free_log_bf(&self, stroke_disp: f64) -> f64 {
        let rate_norm = ((self.cv_x.n_obs as f64) / 12.0).max(1.0);
        let mut norm_diff = (self.log_lik_rest - self.log_lik_free) / rate_norm;
        if norm_diff > 0.0 && stroke_disp > 24.0 {
            // A cursor that already moved > 24-60 px away from onset is NOT parked at onset!
            let atten = ((60.0 - stroke_disp) / 36.0).clamp(0.0, 1.0);
            norm_diff *= atten;
        }
        sanitize(norm_diff, -8.0, 5.0, 0.0)
    }

    /// Filtered CV state `(pos, vel)` for visual trajectory prediction.
    #[inline]
    pub fn filtered_state(&self) -> (Vec2, Vec2) {
        (Vec2::new(self.cv_x.mu[0], self.cv_y.mu[0]), Vec2::new(self.cv_x.mu[1], self.cv_y.mu[1]))
    }

    /// Prepare size-bucketed Theorem A quadratic coefficients ONCE per scoring step (`O(buckets * q)`).
    pub fn prepare_buckets(&mut self, targets: &[Target], now_s: f64, cfg: &PreheatConfig) {
        self.bucket_len = 0;
        if cfg.flags.use_erv_bridge {
            return;
        }

        // Collect unique quantized `(card_w, card_h)` buckets (quantized to nearest 4 px).
        for t in targets {
            let w_q = (t.bounds.w.max(16.0) / 4.0).round() as i32;
            let h_q = (t.bounds.h.max(16.0) / 4.0).round() as i32;
            let mut found = false;
            for b in &self.buckets[..self.bucket_len] {
                if b.w_q == w_q && b.h_q == h_q {
                    found = true;
                    break;
                }
            }
            if !found && self.bucket_len < MAX_SIZE_BUCKETS {
                self.buckets[self.bucket_len] = SizeBucket {
                    w_q,
                    h_q,
                    sigma_wx: (t.bounds.w.max(16.0) / 3.5).max(6.0),
                    sigma_wy: (t.bounds.h.max(16.0) / 3.5).max(6.0),
                    quad_x: [QuadCoeffs::default(); HORIZON_COUNT],
                    quad_y: [QuadCoeffs::default(); HORIZON_COUNT],
                };
                self.bucket_len += 1;
            }
        }
        if self.bucket_len == 0 {
            return;
        }

        let elapsed = (now_s - self.onset_s).max(0.0);
        let sigma = self.effective_sigma_cv;
        let sigma_vt = cfg.sigma_v_term.max(5.0);

        for j in 0..HORIZON_COUNT {
            let tau_j = cfg.horizon_grid_s[j];
            let rem = tau_j - elapsed;
            if rem <= 0.001 {
                continue;
            }
            // Compute canonical terminal information gain (J_delta, h_delta) ONCE per axis per horizon!
            let (jx, hx, base_cx) = compute_canonical_gain(&self.cv_x, tau_j, rem, sigma);
            let (jy, hy, base_cy) = compute_canonical_gain(&self.cv_y, tau_j, rem, sigma);

            for b in &mut self.buckets[..self.bucket_len] {
                b.quad_x[j] = theorem_a_quad(jx, hx, base_cx, b.sigma_wx, sigma_vt);
                b.quad_y[j] = theorem_a_quad(jy, hy, base_cy, b.sigma_wy, sigma_vt);
            }
        }
    }

    /// Evaluate the exact marginalized log Bayes factor + ETA + horizon weights for one candidate card.
    pub fn evaluate_target(&self, target: &Target, now_s: f64, cfg: &PreheatConfig) -> BridgeTargetEval {
        // #49 surgical guard: degenerate rectangle -> -inf; n == 0 observations -> neutral log_bf = 0.0.
        if target.bounds.w <= 0.0
            || target.bounds.h <= 0.0
            || !target.bounds.w.is_finite()
            || !target.bounds.h.is_finite()
        {
            return BridgeTargetEval {
                log_bf: f64::NEG_INFINITY,
                eta_s: 0.35,
                horizon_weights: [0.0; HORIZON_COUNT],
                horizon_rem_s: [0.0; HORIZON_COUNT],
            };
        }
        if self.cv_x.n_obs == 0 {
            let mut weights = [0.0; HORIZON_COUNT];
            let mut rem_arr = [0.0; HORIZON_COUNT];
            let w_sum: f64 = cfg.horizon_weights_s.iter().sum();
            let mut eta_s = 0.0;
            for j in 0..HORIZON_COUNT {
                weights[j] = if w_sum > 0.0 { cfg.horizon_weights_s[j] / w_sum } else { 1.0 / HORIZON_COUNT as f64 };
                rem_arr[j] = cfg.horizon_grid_s[j];
                eta_s += weights[j] * rem_arr[j];
            }
            return BridgeTargetEval { log_bf: 0.0, eta_s, horizon_weights: weights, horizon_rem_s: rem_arr };
        }

        let elapsed = (now_s - self.onset_s).max(0.0);
        let center = target.bounds.center();
        let d_onset = center.dist(self.onset_pos).max(1.0);
        let min_w = target.bounds.min_dim();

        // Fitts-informed log-normal duration prior: mu_T = ln(a + b * log2(1 + D / W)).
        let id_bits = (1.0 + d_onset / min_w).log2();
        let mu_t = (cfg.fitts_a_s + cfg.fitts_b_s * id_bits).max(0.06).ln();
        let inv_sig2 = 1.0 / (cfg.fitts_sigma_t * cfg.fitts_sigma_t).max(1e-4);

        let bucket_idx = self.find_bucket(target.bounds);
        let mut log_terms = [f64::NEG_INFINITY; HORIZON_COUNT];
        let mut rem_arr = [0.0f64; HORIZON_COUNT];
        let mut any_active = false;

        for j in 0..HORIZON_COUNT {
            let tau_j = cfg.horizon_grid_s[j];
            let rem = tau_j - elapsed;
            if rem <= 0.001 {
                continue;
            }
            let log_bf_xy = if cfg.flags.use_erv_bridge {
                let lx = self.erv_x[j].eval_log_lik(center.x);
                let ly = self.erv_y[j].eval_log_lik(center.y);
                if lx.is_finite() && ly.is_finite() { (lx + ly) - self.log_lik_free } else { f64::NEG_INFINITY }
            } else if let Some(bi) = bucket_idx {
                let lx = self.buckets[bi].quad_x[j].eval(center.x);
                let ly = self.buckets[bi].quad_y[j].eval(center.y);
                if lx.is_finite() && ly.is_finite() { lx + ly } else { f64::NEG_INFINITY }
            } else {
                f64::NEG_INFINITY
            };

            if !log_bf_xy.is_finite() {
                continue;
            }
            // LogNormal(tau_j; mu_t, sigma_T^2) density weight * trapezoidal delta_tau_j.
            let ln_tau = tau_j.ln();
            let z = ln_tau - mu_t;
            let log_prior_j = cfg.horizon_weights_s[j].max(1e-6).ln() - ln_tau - 0.5 * z * z * inv_sig2;
            log_terms[j] = log_prior_j + log_bf_xy;
            rem_arr[j] = rem;
            any_active = true;
        }

        if !any_active {
            return BridgeTargetEval {
                log_bf: -20.0,
                eta_s: 0.35,
                horizon_weights: [0.0; HORIZON_COUNT],
                horizon_rem_s: [0.0; HORIZON_COUNT],
            };
        }

        let log_bf = logsumexp_slice(&log_terms);
        let mut weights = [0.0f64; HORIZON_COUNT];
        let mut eta_s = 0.0;
        for j in 0..HORIZON_COUNT {
            if log_terms[j].is_finite() {
                let w = (log_terms[j] - log_bf).exp();
                weights[j] = w;
                eta_s += w * rem_arr[j];
            }
        }

        BridgeTargetEval {
            log_bf: sanitize(log_bf, -60.0, 60.0, -20.0),
            eta_s: sanitize(eta_s, 0.01, 2.0, 0.30),
            horizon_weights: weights,
            horizon_rem_s: rem_arr,
        }
    }

    fn find_bucket(&self, bounds: Rect) -> Option<usize> {
        if self.bucket_len == 0 {
            return None;
        }
        let w_q = (bounds.w.max(16.0) / 4.0).round() as i32;
        let h_q = (bounds.h.max(16.0) / 4.0).round() as i32;
        for (i, b) in self.buckets.iter().enumerate().take(self.bucket_len) {
            if b.w_q == w_q && b.h_q == h_q {
                return Some(i);
            }
        }
        Some(0)
    }
}

#[inline]
fn obs_variance(device: DeviceClass, cfg: &PreheatConfig) -> f64 {
    let jit = match device {
        DeviceClass::Mouse => cfg.sigma_jit_mouse,
        DeviceClass::Trackpad => cfg.sigma_jit_trackpad,
    };
    (1.0 / 12.0) + jit * jit
}

/// Compute canonical terminal information gain `(J_delta, h_delta, base_const)` for one axis/horizon.
/// Guarantees symmetric PSD `J_delta` without ever inverting `J_delta` (#44 critical guard!).
fn compute_canonical_gain(kf: &AxisKf2, tau_j: f64, rem: f64, sigma: f64) -> (Mat2, [f64; 2], f64) {
    let (mu_n, p_n) = AxisKf2::predict_cv(kf.mu, kf.p, rem, sigma);
    let (mu_0, p_0) = AxisKf2::predict_cv(kf.mu0, kf.p0, tau_j, sigma);

    let (Some(p_n_inv), Some(p_0_inv)) = (p_n.inv(), p_0.inv()) else {
        return (Mat2::default(), [0.0, 0.0], f64::NEG_INFINITY);
    };

    let j_delta =
        Mat2 { a00: p_n_inv.a00 - p_0_inv.a00, a01: p_n_inv.a01 - p_0_inv.a01, a11: p_n_inv.a11 - p_0_inv.a11 }
            .clamp_psd();

    let pn_mu = p_n_inv.mul_vec(mu_n);
    let p0_mu = p_0_inv.mul_vec(mu_0);
    let h_delta = [pn_mu[0] - p0_mu[0], pn_mu[1] - p0_mu[1]];

    let log_det_ratio = (p_0.det().max(1e-30) / p_n.det().max(1e-30)).ln();
    let quad_diff = p_0_inv.quad_form(mu_0) - p_n_inv.quad_form(mu_n);
    let base_const = log_det_ratio + quad_diff;
    (j_delta, h_delta, base_const)
}

/// Theorem A quadratic coefficients from canonical `J_tot = J_delta + Sigma_d^{-1}` (strictly PD even at `n=1`!).
fn theorem_a_quad(j_delta: Mat2, h_delta: [f64; 2], base_const: f64, sigma_w: f64, sigma_vt: f64) -> QuadCoeffs {
    if !base_const.is_finite() {
        return QuadCoeffs::default();
    }
    let inv_sw2 = 1.0 / (sigma_w * sigma_w);
    let inv_sv2 = 1.0 / (sigma_vt * sigma_vt);

    // J_tot = J_delta + diag(1/sigma_w^2, 1/sigma_vT^2) — strictly positive definite for all n >= 1!
    let j_tot = Mat2 { a00: j_delta.a00 + inv_sw2, a01: j_delta.a01, a11: j_delta.a11 + inv_sv2 };
    let det_jtot = j_tot.det();
    let Some(j_tot_inv) = j_tot.inv() else {
        return QuadCoeffs::default();
    };

    let a = 0.5 * (j_tot_inv.a00 * inv_sw2 * inv_sw2 - inv_sw2);
    let jinv_h = j_tot_inv.mul_vec(h_delta);
    let b = jinv_h[0] * inv_sw2;
    let log_det_sigma_d = 2.0 * (sigma_w.ln() + sigma_vt.ln());
    let h_quad = h_delta[0] * jinv_h[0] + h_delta[1] * jinv_h[1];
    let c = 0.5 * (base_const - log_det_sigma_d - det_jtot.ln() + h_quad);

    QuadCoeffs { a, b, c, valid: a.is_finite() && b.is_finite() && c.is_finite() }
}

/// Tail-safe `ln(Phi(z2) - Phi(z1))` for standard normal CDF `Phi` (#39 / #44).
/// Guards `z1 >= z2`, reflects positive tails to negative tails, and uses continued-fraction
/// Mills ratio in the deep tail `z < -6.0` so `|z| = 20+` never underflows to `-inf` or `NaN`.
pub fn log_normal_interval(z1: f64, z2: f64) -> f64 {
    if !z1.is_finite() || !z2.is_finite() {
        return f64::NEG_INFINITY;
    }
    if z2 <= z1 {
        return f64::NEG_INFINITY;
    }
    // Reflect when both bounds are positive (or closer to upper tail) so we always compute in lower/central region.
    let (a, b) = if z1 > 0.0 { (-z2, -z1) } else { (z1, z2) };

    // Straddling 0 or moderate range: direct `erfc` is full-precision without catastrophic cancellation.
    if b > -5.5 {
        let p_a = normal_cdf(a);
        let p_b = normal_cdf(b);
        let diff = p_b - p_a;
        if diff > 1e-15 {
            return diff.ln();
        }
    }

    // Both a < b <= -5.5: use log-CDF via continued-fraction Mills ratio:
    // ln(Phi(b) - Phi(a)) = ln Phi(b) + ln(1 - exp(ln Phi(a) - ln Phi(b))).
    let la = log_normal_cdf_neg(a);
    let lb = log_normal_cdf_neg(b);
    let delta = (la - lb).min(-1e-16);
    lb + (-delta.exp_m1()).max(1e-300).ln()
}

/// Log standard normal CDF `ln(Phi(z))` accurate for `z <= 0`, including deep tail `z = -20.. -100`.
#[inline]
fn log_normal_cdf_neg(z: f64) -> f64 {
    let x = -z; // x >= 0
    if x < 5.5 {
        return normal_cdf(z).max(1e-300).ln();
    }
    // Laplace continued fraction for Mills ratio R(x) = (1 - Phi(x)) / phi(x) = 1 / (x + 1 / (x + 2 / (x + ...)))
    let mut cf = x;
    for k in (1..=12).rev() {
        cf = x + (k as f64) / cf;
    }
    let mills = 1.0 / cf;
    -0.5 * LN_2PI - 0.5 * x * x + mills.ln()
}

/// Standard normal CDF via Abramowitz-Stegun 7.1.26 (`|err| < 1.5e-7`, exact symmetry).
#[inline]
fn normal_cdf(z: f64) -> f64 {
    0.5 * erfc_approx(-z / SQRT_2)
}

#[inline]
fn erfc_approx(x: f64) -> f64 {
    let ax = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * ax);
    let poly =
        t * (0.254_829_592 + t * (-0.284_496_736 + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    let r = poly * (-ax * ax).exp();
    if x >= 0.0 { r } else { 2.0 - r }
}

/// Helper to compute 2D landing covariance ellipse directly from posterior-weighted target centers + bridge uncertainty.
pub fn combine_log_null(log_pi_free: f64, log_pi_rest: f64, rest_vs_free_bf: f64) -> f64 {
    logsumexp2(log_pi_free, log_pi_rest + rest_vs_free_bf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theorem_a_is_strictly_pd_and_finite_at_n1() {
        // #44 critical guard: at n=1, J_delta is rank-1 singular, yet J_tot = J_delta + Sigma_d^{-1} MUST stay PD.
        let cfg = PreheatConfig::default();
        let mut be = BridgeEngine::new();
        let card = Target { id: 1, bounds: Rect::new(400.0, 200.0, 285.0, 160.0), ..Default::default() };
        let k0 = KinematicState { now_s: 0.0, pos: Vec2::new(100.0, 200.0), stroke_reset: true, ..Default::default() };
        be.ingest(&k0, 1.0, 0.0, &cfg);
        let k1 = KinematicState {
            now_s: 0.008,
            dt_s: 0.008,
            pos: Vec2::new(108.0, 200.0),
            speed: 1000.0,
            ..Default::default()
        };
        be.ingest(&k1, 1.0, 0.0, &cfg);
        be.prepare_buckets(&[card], 0.008, &cfg);
        let ev = be.evaluate_target(&card, 0.008, &cfg);
        assert!(ev.log_bf.is_finite(), "n=1 log_bf must be finite, got {}", ev.log_bf);
        assert!(ev.eta_s.is_finite() && ev.eta_s > 0.0);
        let wsum: f64 = ev.horizon_weights.iter().sum();
        assert!((wsum - 1.0).abs() < 1e-9);
    }

    #[test]
    fn heterogeneous_card_buckets_distinguish_hero_shelf_sheet_calendar() {
        let cfg = PreheatConfig::default();
        let mut be = BridgeEngine::new();
        let targets = [
            Target { id: 1, bounds: Rect::new(40.0, 80.0, 1200.0, 459.0), ..Default::default() }, // Hero
            Target { id: 2, bounds: Rect::new(40.0, 560.0, 285.0, 160.0), ..Default::default() }, // Shelf
            Target { id: 3, bounds: Rect::new(350.0, 560.0, 211.0, 119.0), ..Default::default() }, // Sheet
            Target { id: 4, bounds: Rect::new(600.0, 560.0, 159.0, 89.0), ..Default::default() }, // Calendar
        ];
        be.reanchor(Vec2::new(100.0, 600.0), 0.0, DeviceClass::Mouse, &cfg);
        let k1 = KinematicState {
            now_s: 0.016,
            dt_s: 0.016,
            pos: Vec2::new(120.0, 600.0),
            speed: 1200.0,
            ..Default::default()
        };
        be.ingest(&k1, 1.0, 0.0, &cfg);
        be.prepare_buckets(&targets, 0.016, &cfg);
        assert_eq!(be.bucket_len, 4);
        for t in &targets {
            let ev = be.evaluate_target(t, 0.016, &cfg);
            assert!(ev.log_bf.is_finite());
        }
    }

    #[test]
    fn log_normal_interval_handles_deep_tails_and_edge_cases() {
        // Deep negative and positive tails at |z| = 20 must be finite and symmetric!
        let neg = log_normal_interval(-20.5, -20.0);
        let pos = log_normal_interval(20.0, 20.5);
        assert!(neg.is_finite() && neg < -190.0 && neg > -220.0, "neg={neg}");
        assert!((neg - pos).abs() < 1e-10, "symmetry err: {} vs {}", neg, pos);
        // Reversed / degenerate intervals return -inf (never NaN).
        assert_eq!(log_normal_interval(1.0, 1.0), f64::NEG_INFINITY);
        assert_eq!(log_normal_interval(2.0, 1.0), f64::NEG_INFINITY);
        // Central interval [-1, 1] ~ ln(0.682689) = -0.3817
        let mid = log_normal_interval(-1.0, 1.0);
        assert!((mid - 0.682_689_49_f64.ln()).abs() < 1e-4, "mid={mid}");
    }

    #[test]
    fn theorem_b_erv_bridge_runs_cleanly_and_prefers_approached_card() {
        let mut cfg = PreheatConfig::default();
        cfg.flags.use_erv_bridge = true;
        let mut be = BridgeEngine::new();
        let target_a = Target { id: 1, bounds: Rect::new(500.0, 200.0, 200.0, 120.0), ..Default::default() };
        let target_b = Target { id: 2, bounds: Rect::new(500.0, 600.0, 200.0, 120.0), ..Default::default() };
        be.reanchor(Vec2::new(100.0, 260.0), 0.0, DeviceClass::Mouse, &cfg);
        for i in 1..=20 {
            let t = i as f64 * 0.016;
            let s = (t / 0.35).min(1.0);
            let x = 100.0 + 500.0 * (3.0 * s * s - 2.0 * s * s * s);
            let kin =
                KinematicState { now_s: t, dt_s: 0.016, pos: Vec2::new(x, 260.0), speed: 600.0, ..Default::default() };
            be.ingest(&kin, 1.0, 0.0, &cfg);
        }
        let eva = be.evaluate_target(&target_a, 0.32, &cfg);
        let evb = be.evaluate_target(&target_b, 0.32, &cfg);
        assert!(eva.log_bf.is_finite() && evb.log_bf.is_finite());
        assert!(eva.log_bf > evb.log_bf + 3.0, "ERV should strongly prefer target A: {} vs {}", eva.log_bf, evb.log_bf);
    }

    #[test]
    fn slot3a_handles_n0_and_zero_width_targets_cleanly() {
        let cfg = PreheatConfig::default();
        let mut be = BridgeEngine::new();
        be.reanchor(Vec2::new(100.0, 100.0), 0.0, DeviceClass::Mouse, &cfg);
        let valid = Target { id: 1, bounds: Rect::new(200.0, 200.0, 200.0, 120.0), ..Default::default() };
        let zero_w = Target { id: 2, bounds: Rect::new(200.0, 200.0, 0.0, 120.0), ..Default::default() };
        assert_eq!(be.evaluate_target(&valid, 0.0, &cfg).log_bf, 0.0);
        assert_eq!(be.evaluate_target(&zero_w, 0.0, &cfg).log_bf, f64::NEG_INFINITY);
    }
}
