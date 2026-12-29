//! Slot 3c — Exponentially Fading Memory (EFM) Path Signatures on dimensionless `(t, x, y)`
//! with exact `phi(lambda * dt)` Taylor guard and lossless 14-dim `SO(2)` irreducible
//! decomposition (#35, #44, #45).

use crate::config::{PreheatConfig, Target, Vec2, sanitize};

/// Exact `phi(z) = (1 - exp(-z)) / z` with 4th-order Taylor expansion for `z < 1e-4`.
#[inline]
pub fn phi_efm(z: f64) -> f64 {
    if z.abs() < 1e-4 { 1.0 - 0.5 * z + (z * z) / 6.0 - (z * z * z) / 24.0 } else { (-(-z).exp_m1()) / z }
}

/// Homogeneous compression `psi_k(u) = sign(u) * |u|^(1/k)` for Level-`k` signature invariants.
#[inline]
fn psi_compress(u: f64, level: u32) -> f64 {
    let a = u.abs();
    if a < 1e-18 {
        return 0.0;
    }
    let mag = match level {
        1 => a,
        2 => a.sqrt(),
        3 => a.cbrt(),
        _ => a.powf(1.0 / f64::from(level)),
    };
    u.signum() * mag
}

/// Depth-3 EFM Signature bank (`3 + 9 + 27 = 39` `f64`s, strictly stack-allocated, zero drift).
#[derive(Clone, Copy, Debug)]
pub struct EfmBank3 {
    pub lambda: f64,
    pub s1: [f64; 3],
    pub s2: [[f64; 3]; 3],
    pub s3: [[[f64; 3]; 3]; 3],
}

impl EfmBank3 {
    pub fn new(tau_s: f64) -> Self {
        Self { lambda: 1.0 / tau_s.max(1e-4), s1: [0.0; 3], s2: [[0.0; 3]; 3], s3: [[[0.0; 3]; 3]; 3] }
    }

    pub fn reset(&mut self) {
        self.s1 = [0.0; 3];
        self.s2 = [[0.0; 3]; 3];
        self.s3 = [[[0.0; 3]; 3]; 3];
    }

    /// Damp all levels multiplicatively on curvature inflection (#28 / #45).
    pub fn damp(&mut self, factor: f64) {
        let f = factor.clamp(0.0, 1.0);
        let f2 = f * f;
        let f3 = f2 * f;
        for i in 0..3 {
            self.s1[i] *= f;
            for j in 0..3 {
                self.s2[i][j] *= f2;
                for val in &mut self.s3[i][j] {
                    *val *= f3;
                }
            }
        }
    }

    /// Exact closed-form piecewise-linear EFM update on dimensionless increment `dx = [dt_tilde, dx_tilde, dy_tilde]`.
    pub fn update(&mut self, dt_s: f64, dx: [f64; 3]) {
        if dt_s < 0.0 || !dt_s.is_finite() {
            return;
        }
        let z = self.lambda * dt_s;
        let e1 = (-z).exp();
        let e2 = e1 * e1;
        let e3 = e2 * e1;
        let scale = phi_efm(z);
        let d = [dx[0] * scale, dx[1] * scale, dx[2] * scale];

        let prev1 = self.s1;
        let prev2 = self.s2;

        // Level 3: e^{-3z} S3 + e^{-2z} (S2 x d) + 0.5 e^{-z} (S1 x d^2) + (1/6) d^3
        for i in 0..3 {
            for j in 0..3 {
                let d_ij = d[i] * d[j];
                for k in 0..3 {
                    self.s3[i][j][k] = e3 * self.s3[i][j][k]
                        + e2 * prev2[i][j] * d[k]
                        + 0.5 * e1 * prev1[i] * d[j] * d[k]
                        + (1.0 / 6.0) * d_ij * d[k];
                }
            }
        }
        // Level 2: e^{-2z} S2 + e^{-z} (S1 x d) + 0.5 d^2
        for i in 0..3 {
            for j in 0..3 {
                self.s2[i][j] = e2 * prev2[i][j] + e1 * prev1[i] * d[j] + 0.5 * d[i] * d[j];
            }
        }
        // Level 1: e^{-z} S1 + d
        for i in 0..3 {
            self.s1[i] = e1 * prev1[i] + d[i];
        }
    }

    /// Exact lossless 14-dim `SO(2)` irreducible decomposition of the depth-3 Log-Signature (#35).
    pub fn irreps(&self) -> So2Irreps {
        let s1 = &self.s1;
        let s2 = &self.s2;
        let s3 = &self.s3;

        // Level 2 log-signature: L^{ij} = S^{ij} - 0.5 * S^i S^j (skew-symmetric).
        let l01 = s2[0][1] - 0.5 * s1[0] * s1[1];
        let l02 = s2[0][2] - 0.5 * s1[0] * s1[2];
        let l12 = 0.5 * (s2[1][2] - s2[2][1]);

        // Helper for exact Level 3 log-signature entry:
        // L^{ijk} = S^{ijk} - 0.5 * (S^i S^{jk} + S^{ij} S^k) + (1/3) S^i S^j S^k
        let l3 = |i: usize, j: usize, k: usize| -> f64 {
            s3[i][j][k] - 0.5 * (s1[i] * s2[j][k] + s2[i][j] * s1[k]) + (1.0 / 3.0) * s1[i] * s1[j] * s1[k]
        };

        let l011 = l3(0, 1, 1);
        let l022 = l3(0, 2, 2);
        let l012 = l3(0, 1, 2);
        let l021 = l3(0, 2, 1);
        let l001 = l3(0, 0, 1);
        let l002 = l3(0, 0, 2);
        let l112 = l3(1, 1, 2);
        let l122 = l3(1, 2, 2);

        So2Irreps {
            // 4 SO(2) Scalars
            s_t: s1[0],
            a_xy: l12,
            i_3a: l011 + l022,
            i_3b: l012 - l021,
            // 4 Spin-1 Vectors
            v_1: Vec2::new(s1[1], s1[2]),
            v_2t: Vec2::new(l01, l02),
            v_3s: Vec2::new(l112, -l122),
            v_3t: Vec2::new(l001, l002),
            // 1 Spin-2 Quadrupole
            q_3: Vec2::new(l011 - l022, l012 + l021),
        }
    }
}

/// Depth-2 EFM Signature bank (`3 + 9 = 12` `f64`s) for the slow `750 ms` browse/hover regime scale.
#[derive(Clone, Copy, Debug)]
pub struct EfmBank2 {
    pub lambda: f64,
    pub s1: [f64; 3],
    pub s2: [[f64; 3]; 3],
}

impl EfmBank2 {
    pub fn new(tau_s: f64) -> Self {
        Self { lambda: 1.0 / tau_s.max(1e-4), s1: [0.0; 3], s2: [[0.0; 3]; 3] }
    }

    pub fn reset(&mut self) {
        self.s1 = [0.0; 3];
        self.s2 = [[0.0; 3]; 3];
    }

    pub fn update(&mut self, dt_s: f64, dx: [f64; 3]) {
        if dt_s < 0.0 || !dt_s.is_finite() {
            return;
        }
        let z = self.lambda * dt_s;
        let e1 = (-z).exp();
        let e2 = e1 * e1;
        let scale = phi_efm(z);
        let d = [dx[0] * scale, dx[1] * scale, dx[2] * scale];
        let prev1 = self.s1;
        for i in 0..3 {
            for j in 0..3 {
                self.s2[i][j] = e2 * self.s2[i][j] + e1 * prev1[i] * d[j] + 0.5 * d[i] * d[j];
            }
        }
        for i in 0..3 {
            self.s1[i] = e1 * prev1[i] + d[i];
        }
    }

    #[inline]
    pub fn a_xy(&self) -> f64 {
        0.5 * (self.s2[1][2] - self.s2[2][1])
    }

    #[inline]
    pub fn v_2t(&self) -> Vec2 {
        Vec2::new(self.s2[0][1] - 0.5 * self.s1[0] * self.s1[1], self.s2[0][2] - 0.5 * self.s1[0] * self.s1[2])
    }
}

/// Complete 14-dimensional `SO(2)` irreducible decomposition of a depth-3 Log-Signature (#35).
#[derive(Clone, Copy, Debug, Default)]
pub struct So2Irreps {
    /// Scalar 1: faded effective time window `S^t`.
    pub s_t: f64,
    /// Scalar 2: Spatial Lévy Signed Area `A_xy = L^{12}` (curvature / circling / avoidance).
    pub a_xy: f64,
    /// Scalar 3: Speed-energy asymmetry `I_3a = L^{011} + L^{022}`.
    pub i_3a: f64,
    /// Scalar 4: Chirality rate `I_3b = L^{012} - L^{021}`.
    pub i_3b: f64,
    /// Spin-1 Vector 1: Faded displacement `v_1 = (S^x, S^y)`.
    pub v_1: Vec2,
    /// Spin-1 Vector 2: Time-space Lévy area `v_2t = (A_tx, A_ty)` (noise-free braking/launch skew!).
    pub v_2t: Vec2,
    /// Spin-1 Vector 3: Spatial S-curve / overshoot `v_3s = (L^{112}, -L^{122})`.
    pub v_3s: Vec2,
    /// Spin-1 Vector 4: Integral jerk / braking-onset curvature `v_3t = (L^{001}, L^{002})`.
    pub v_3t: Vec2,
    /// Spin-2 Quadrupole: `q_3 = (L^{011} - L^{022}, L^{012} + L^{021})`.
    pub q_3: Vec2,
}

/// Multi-scale EFM bank (2 depth-3 banks at 80 ms & 250 ms + 1 depth-2 slow bank at 750 ms).
#[derive(Clone, Debug)]
pub struct EfmSignatureBank {
    pub fast: EfmBank3,
    pub mid: EfmBank3,
    pub slow: EfmBank2,
    last_pos: Vec2,
    has_pos: bool,
    // Cached global irreps computed once per scoring tick.
    pub irreps_fast: So2Irreps,
    pub irreps_mid: So2Irreps,
    pub slow_a_xy: f64,
}

impl Default for EfmSignatureBank {
    fn default() -> Self {
        Self::new()
    }
}

impl EfmSignatureBank {
    pub fn new() -> Self {
        Self {
            fast: EfmBank3::new(0.080),
            mid: EfmBank3::new(0.250),
            slow: EfmBank2::new(0.750),
            last_pos: Vec2::ZERO,
            has_pos: false,
            irreps_fast: So2Irreps::default(),
            irreps_mid: So2Irreps::default(),
            slow_a_xy: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.fast.reset();
        self.mid.reset();
        self.slow.reset();
        self.has_pos = false;
        self.irreps_fast = So2Irreps::default();
        self.irreps_mid = So2Irreps::default();
        self.slow_a_xy = 0.0;
    }

    /// Ingest a dimensionless scaled pointer step (`t_scale_s`, `card_pitch_px`).
    pub fn ingest(
        &mut self,
        pos: Vec2,
        dt_s: f64,
        t_scale_s: f64,
        card_pitch_px: f64,
        stroke_reset: bool,
        inflection_triggered: bool,
    ) {
        if !self.has_pos || stroke_reset {
            self.fast.reset();
            self.mid.reset();
            if !self.has_pos {
                self.slow.reset();
            }
            self.last_pos = pos;
            self.has_pos = true;
            return;
        }
        if inflection_triggered {
            // Damp fast bank by 0.35 on inflection (#28 / #45).
            self.fast.damp(0.35);
        }
        let inv_t = 1.0 / t_scale_s.clamp(0.10, 2.0);
        let inv_l = 1.0 / card_pitch_px.clamp(60.0, 800.0);
        let dx = [dt_s * inv_t, (pos.x - self.last_pos.x) * inv_l, (pos.y - self.last_pos.y) * inv_l];
        self.fast.update(dt_s, dx);
        self.mid.update(dt_s, dx);
        self.slow.update(dt_s, dx);
        self.last_pos = pos;
    }

    /// Extract global 14-dim `SO(2)` irreps ONCE before the `K`-card loop.
    pub fn extract_global(&mut self) {
        self.irreps_fast = self.fast.irreps();
        self.irreps_mid = self.mid.irreps();
        self.slow_a_xy = self.slow.a_xy();
    }

    /// Project cached global irreps into candidate card `target`'s polar frame `(u, u_perp)`
    /// with ZERO trigonometric calls (~12 FMAs/card) and return linear interpretable EFM log-evidence (#44 fix #2).
    pub fn score_target(&self, target: &Target, pos: Vec2, cfg: &PreheatConfig) -> f64 {
        if !cfg.flags.use_efm_signatures {
            return 0.0;
        }
        let to_card = target.bounds.center() - pos;
        let dist = to_card.norm();
        if dist < 1e-6 {
            return 0.0;
        }
        let inv_d = 1.0 / dist;
        let u = Vec2::new(to_card.x * inv_d, to_card.y * inv_d);
        let u_perp = Vec2::new(-u.y, u.x);

        // Fast bank (80 ms): braking/launch time-space area A_{t||} < 0 means fast-early then braking toward target!
        let f = &self.irreps_fast;
        let m = &self.irreps_mid;

        let disp_par_f = f.v_1.dot(u);
        let disp_perp_f = f.v_1.dot(u_perp).abs();
        let a_t_par_f = f.v_2t.dot(u);
        let a_t_par_m = m.v_2t.dot(u);

        // Homogeneous compression psi_k(u):
        // Braking toward card => negative A_{t||} => reward (-psi_2(A_{t||})) when approaching (disp_par > 0).
        let approach_gate = if disp_par_f > 0.02 { 1.0 } else { 0.0 };
        let brake_cue_f = -psi_compress(a_t_par_f, 2);
        let brake_cue_m = -psi_compress(a_t_par_m, 2);
        let align_cue = psi_compress(disp_par_f, 1) - 0.65 * psi_compress(disp_perp_f, 1);

        let mut score = 0.70 * align_cue + approach_gate * (0.85 * brake_cue_f + 0.40 * brake_cue_m);

        // Optional depth-3 irreps (explicitly ablatable via `FeatureFlags::efm_depth3`!).
        if cfg.flags.efm_depth3 {
            // Spin-1 spatial S-curve / overshoot correction vector v_3s projected along target ray.
            let s_curve_par = psi_compress(f.v_3s.dot(u), 3);
            let jerk_par = psi_compress(f.v_3t.dot(u), 3);
            // Spin-2 quadrupole projection onto (u_x^2 - u_y^2, 2 u_x u_y) — zero trig!
            let q_basis = Vec2::new(u.x * u.x - u.y * u.y, 2.0 * u.x * u.y);
            let quad_par = psi_compress(m.q_3.dot(q_basis), 3);
            score += 0.25 * s_curve_par - 0.20 * jerk_par + 0.15 * quad_par;
        }

        sanitize(score, -4.0, 4.0, 0.0)
    }

    /// Interpretable null-hypothesis signature residual `r_null` (circling/fidgeting/wandering without goal).
    pub fn null_residual(&self, speed_ratio: f64, min_card_dist: f64, chrome_ray: bool, cfg: &PreheatConfig) -> f64 {
        if !cfg.flags.use_efm_signatures {
            return if chrome_ray { 2.5 } else { 0.0 };
        }
        // Large Lévy area |A_xy| with small net displacement indicates circling/fidgeting/avoidance!
        let slow_circle = psi_compress(self.slow_a_xy.abs(), 2);
        let mid_circle = psi_compress(self.irreps_mid.a_xy.abs(), 2);
        let net_disp = self.irreps_mid.v_1.norm() + 0.15;
        let circling_ratio = (mid_circle / net_disp).clamp(0.0, 3.0);

        let depth3_term = if cfg.flags.efm_depth3 { 0.20 * psi_compress(self.irreps_mid.i_3a.abs(), 3) } else { 0.0 };
        let chrome_boost = if chrome_ray { 2.4 } else { 0.0 };
        let far_pen = ((min_card_dist - 120.0) / 300.0).clamp(0.0, 1.5);
        let raw = 0.55 * slow_circle
            + 0.45 * circling_ratio
            + depth3_term
            + 0.15 * speed_ratio.min(3.0)
            + far_pen
            + chrome_boost;
        sanitize(raw, -2.0, 6.0, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn efm_so2_irreps_are_exact_under_arbitrary_rotation_to_1e12() {
        // Verify all 4 scalars, 4 spin-1 vectors, and 1 spin-2 quadrupole under R_theta (theta = 1.17 rad).
        let theta = 1.17_f64;
        let (s, c) = theta.sin_cos();
        let rot = |x: f64, y: f64| (c * x - s * y, s * x + c * y);
        let rot2 = |x: f64, y: f64| {
            let (s2, c2) = (2.0 * theta).sin_cos();
            (c2 * x - s2 * y, s2 * x + c2 * y)
        };

        let mut b_orig = EfmBank3::new(0.250);
        let mut b_rot = EfmBank3::new(0.250);
        // Arbitrary non-trivial curved path with irregular dt steps.
        let steps = [
            (0.007, 0.12, -0.05),
            (0.013, 0.25, 0.18),
            (0.005, -0.08, 0.31),
            (0.019, 0.14, 0.22),
            (0.011, 0.09, -0.17),
            (0.008, -0.15, -0.09),
        ];
        for (dt, dx, dy) in steps {
            b_orig.update(dt, [dt / 0.35, dx, dy]);
            let (rx, ry) = rot(dx, dy);
            b_rot.update(dt, [dt / 0.35, rx, ry]);
        }

        let i0 = b_orig.irreps();
        let i1 = b_rot.irreps();

        // 4 Scalars strictly invariant.
        assert!((i0.s_t - i1.s_t).abs() < 1e-12);
        assert!((i0.a_xy - i1.a_xy).abs() < 1e-12, "a_xy err: {}", (i0.a_xy - i1.a_xy).abs());
        assert!((i0.i_3a - i1.i_3a).abs() < 1e-12, "i_3a err: {}", (i0.i_3a - i1.i_3a).abs());
        assert!((i0.i_3b - i1.i_3b).abs() < 1e-12, "i_3b err: {}", (i0.i_3b - i1.i_3b).abs());

        // 4 Spin-1 Vectors rotate exactly by R_theta.
        for (v0, v1, name) in [
            (i0.v_1, i1.v_1, "v_1"),
            (i0.v_2t, i1.v_2t, "v_2t"),
            (i0.v_3s, i1.v_3s, "v_3s"),
            (i0.v_3t, i1.v_3t, "v_3t"),
        ] {
            let (ex, ey) = rot(v0.x, v0.y);
            assert!(
                (ex - v1.x).abs() < 1e-12 && (ey - v1.y).abs() < 1e-12,
                "{name} rotation err: ({}, {}) vs ({}, {})",
                ex,
                ey,
                v1.x,
                v1.y
            );
        }

        // 1 Spin-2 Quadrupole rotates exactly by R_{2*theta}.
        let (qx, qy) = rot2(i0.q_3.x, i0.q_3.y);
        assert!(
            (qx - i1.q_3.x).abs() < 1e-12 && (qy - i1.q_3.y).abs() < 1e-12,
            "q_3 rotation err: ({}, {}) vs ({}, {})",
            qx,
            qy,
            i1.q_3.x,
            i1.q_3.y
        );
    }

    #[test]
    fn efm_phi_taylor_guard_matches_exact_across_boundary() {
        let z: f64 = 1e-4;
        let taylor = 1.0 - 0.5 * z + (z * z) / 6.0 - (z * z * z) / 24.0;
        let exact = (-(-z).exp_m1()) / z;
        assert!((taylor - exact).abs() < 1e-12);
        assert_eq!(phi_efm(0.0), 1.0);
    }
}
