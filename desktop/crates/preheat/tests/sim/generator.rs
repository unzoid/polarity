//! MIT-clean deterministic biomechanical pointer trajectory simulator (#24, #25, #37).
//!
//! Generates all 5 positive click classes + all 6 adversarial negative classes across
//! 3 hardware device profiles (125 Hz mouse, 1000 Hz mouse, 60-125 Hz clutching trackpad)
//! and multi-trial user sessions with personal speed scale and wrist-arc curvature bias.

use super::layouts::{LayoutKind, LayoutScene};
use polarity_preheat::{ScrollInput, Target, TargetId, Vec2};

/// Fast deterministic SplitMix64 + Xoshiro256++ PRNG (zero dependencies).
#[derive(Clone, Debug)]
pub struct Rng {
    s: [u64; 4],
}

impl Rng {
    pub fn from_seed(mut seed: u64) -> Self {
        let mut next = || {
            seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = seed;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };
        Self { s: [next(), next(), next(), next()] }
    }

    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        let result = (self.s[0].wrapping_add(self.s[3])).rotate_left(23).wrapping_add(self.s[0]);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        result
    }

    #[inline]
    pub fn f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }

    #[inline]
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f64()
    }

    #[inline]
    pub fn usize(&mut self, n: usize) -> usize {
        if n <= 1 { 0 } else { (self.next_u64() as usize) % n }
    }

    /// Standard normal via Box-Muller transform.
    #[inline]
    pub fn normal(&mut self) -> f64 {
        let u1 = self.f64().max(1e-12);
        let u2 = self.f64();
        (-2.0 * u1.ln()).sqrt() * (core::f64::consts::TAU * u2).cos()
    }
}

/// Hardware / input-device sampling profile.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceProfile {
    Mouse125Hz,
    Mouse1000Hz,
    TrackpadClutch,
}

#[allow(dead_code)]
impl DeviceProfile {
    pub const ALL: [Self; 3] = [Self::Mouse125Hz, Self::Mouse1000Hz, Self::TrackpadClutch];

    pub fn name(self) -> &'static str {
        match self {
            Self::Mouse125Hz => "Mouse125Hz",
            Self::Mouse1000Hz => "Mouse1000Hz",
            Self::TrackpadClutch => "TrackpadClutch",
        }
    }
}

/// Individual user biomechanical traits (for testing online per-user adaptation).
#[derive(Clone, Copy, Debug)]
pub struct UserProfile {
    /// Movement speed multiplier (`0.72` deliberate .. `1.45` fast flick).
    pub speed_mult: f64,
    /// Personal verification dwell before `mousedown` (s).
    pub base_dwell_s: f64,
    /// Directional wrist-arc curvature bias (rad/px) on clean swipes.
    pub wrist_bias_c0: f64,
    pub wrist_bias_c1: f64,
}

impl UserProfile {
    pub fn sample(rng: &mut Rng) -> Self {
        Self {
            speed_mult: rng.range(0.75, 1.45),
            base_dwell_s: rng.range(0.055, 0.190),
            wrist_bias_c0: rng.range(-0.0014, 0.0014),
            wrist_bias_c1: rng.range(-0.0012, 0.0012),
        }
    }
}

/// All 11 episode classes (5 positive clicks + 6 adversarial negatives).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EpisodeKind {
    // 5 Positive Click Classes
    Ballistic,
    CurvedAvoidance,
    MidFlightSwitch,
    MultiSubmovement,
    DiagonalCrossing,
    // 6 Adversarial Negative Classes
    ReadingScan,
    ChromeExit,
    ScrollUnderCursor,
    ParkedTremor,
    ViolentShake,
    HoverNoClick,
}

#[allow(dead_code)]
impl EpisodeKind {
    pub const POSITIVES: [Self; 5] =
        [Self::Ballistic, Self::CurvedAvoidance, Self::MidFlightSwitch, Self::MultiSubmovement, Self::DiagonalCrossing];
    pub const NEGATIVES: [Self; 6] = [
        Self::ReadingScan,
        Self::ChromeExit,
        Self::ScrollUnderCursor,
        Self::ParkedTremor,
        Self::ViolentShake,
        Self::HoverNoClick,
    ];

    pub fn is_positive(self) -> bool {
        matches!(
            self,
            Self::Ballistic
                | Self::CurvedAvoidance
                | Self::MidFlightSwitch
                | Self::MultiSubmovement
                | Self::DiagonalCrossing
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ballistic => "Pos:Ballistic",
            Self::CurvedAvoidance => "Pos:CurvedArc",
            Self::MidFlightSwitch => "Pos:MidSwitch",
            Self::MultiSubmovement => "Pos:Submove",
            Self::DiagonalCrossing => "Pos:DiagCross",
            Self::ReadingScan => "Neg:ReadScan",
            Self::ChromeExit => "Neg:ChromeExit",
            Self::ScrollUnderCursor => "Neg:ScrollUnder",
            Self::ParkedTremor => "Neg:ParkTremor",
            Self::ViolentShake => "Neg:Shake37",
            Self::HoverNoClick => "Neg:HoverNoClick",
        }
    }
}

/// Discrete event in a simulated episode.
#[derive(Clone, Debug)]
pub enum SimEvent {
    Move { t_s: f64, pos: Vec2, scroll_vel_px_s: f64, scroll_dy: f64, newly_revealed: bool },
    Scroll(ScrollInput),
    MouseDown { t_s: f64, pos: Vec2 },
    Click { t_s: f64, target_id: TargetId },
    Exit { t_s: f64 },
}

/// Complete simulated interaction episode.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Episode {
    pub kind: EpisodeKind,
    pub layout: LayoutScene,
    pub device: DeviceProfile,
    pub clicked_target: Option<TargetId>,
    pub mousedown_s: Option<f64>,
    pub click_s: Option<f64>,
    /// Intermediate card IDs traversed during positive reaches (for Pass-Through FPR).
    pub traversed_intermediates: Vec<TargetId>,
    pub events: Vec<SimEvent>,
}

/// Normalized Sigma-Lognormal cumulative progress `S(u) in [0, 1]` for `u in [0, 1]`.
/// Uses `Phi((ln(t) - mu) / sigma)` mapped smoothly onto `[0, 1]` (Plamondon 1995).
fn sigma_lognormal_progress(u: f64, mu: f64, sigma: f64) -> f64 {
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    let t = u * 1.15;
    let z = (t.ln() - mu) / sigma.max(0.12);
    let cdf = 0.5 * (1.0 + erf_approx(z / core::f64::consts::SQRT_2));
    let z_end = (1.15_f64.ln() - mu) / sigma.max(0.12);
    let cdf_end = 0.5 * (1.0 + erf_approx(z_end / core::f64::consts::SQRT_2));
    (cdf / cdf_end.max(1e-6)).clamp(0.0, 1.0)
}

/// Minimum-jerk 5th-order polynomial progress `10 u^3 - 15 u^4 + 6 u^5`.
#[inline]
fn min_jerk(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * u * (10.0 + u * (-15.0 + 6.0 * u))
}

/// Abramowitz & Stegun 7.1.26 erf approximation (max error 1.5e-7).
fn erf_approx(x: f64) -> f64 {
    let sign = x.signum();
    let a = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * a);
    let y = 1.0
        - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t + 0.254_829_592)
            * t
            * (-a * a).exp();
    sign * y
}

/// Sample a realistic click point inside `target` (Gaussian around center, clamped inside bounds).
fn sample_aim_point(target: &Target, rng: &mut Rng) -> Vec2 {
    let c = target.bounds.center();
    let dx = (rng.normal() * 0.16 * target.bounds.w).clamp(-0.42 * target.bounds.w, 0.42 * target.bounds.w);
    let dy = (rng.normal() * 0.16 * target.bounds.h).clamp(-0.42 * target.bounds.h, 0.42 * target.bounds.h);
    Vec2::new(c.x + dx, c.y + dy)
}

/// Build the hardware timestamp sequence over `[0, total_s]` for `device`.
fn sample_timestamps(total_s: f64, device: DeviceProfile, rng: &mut Rng) -> Vec<f64> {
    let mut ts = Vec::with_capacity((total_s * 200.0) as usize + 16);
    let mut t = 0.0;
    ts.push(t);
    while t < total_s {
        let dt = match device {
            DeviceProfile::Mouse125Hz => (0.008 + rng.normal() * 0.0012).clamp(0.004, 0.014),
            DeviceProfile::Mouse1000Hz => {
                // Mix of 1ms polling and occasional 0.2ms USB micro-bursts.
                if rng.f64() < 0.08 { 0.00025 } else { (0.001 + rng.normal() * 0.00015).clamp(0.0006, 0.002) }
            }
            DeviceProfile::TrackpadClutch => (0.011 + rng.normal() * 0.0025).clamp(0.006, 0.020),
        };
        t += dt;
        ts.push(t.min(total_s));
    }
    ts
}

/// Apply device noise & integer-pixel quantization to a continuous position.
fn apply_device_noise(pos: Vec2, device: DeviceProfile, rng: &mut Rng) -> Vec2 {
    let sigma = match device {
        DeviceProfile::Mouse125Hz => 0.30,
        DeviceProfile::Mouse1000Hz => 0.42,
        DeviceProfile::TrackpadClutch => 1.15,
    };
    let nx = pos.x + rng.normal() * sigma;
    let ny = pos.y + rng.normal() * sigma;
    match device {
        DeviceProfile::Mouse125Hz | DeviceProfile::Mouse1000Hz => Vec2::new(nx.round(), ny.round()),
        DeviceProfile::TrackpadClutch => Vec2::new((nx * 2.0).round() * 0.5, (ny * 2.0).round() * 0.5),
    }
}

/// Compute Fitts movement duration in seconds for distance `dist` and target width `w`.
fn fitts_duration(dist: f64, w: f64, device: DeviceProfile, user: &UserProfile, rng: &mut Rng) -> f64 {
    let id = (dist / w.max(20.0) + 1.0).log2();
    let (a, b) = match device {
        DeviceProfile::TrackpadClutch => (0.11, 0.165),
        _ => (0.085, 0.125),
    };
    let mean = (a + b * id) / user.speed_mult;
    (mean * (rng.normal() * 0.16).exp()).clamp(0.18, 1.10)
}

/// Generate a single deterministic episode of class `kind` on `layout_kind` with `device` & `user`.
pub fn generate_episode(
    kind: EpisodeKind,
    layout_kind: LayoutKind,
    device: DeviceProfile,
    user: &UserProfile,
    t0: f64,
    rng: &mut Rng,
) -> Episode {
    let layout = LayoutScene::build(layout_kind);
    let n = layout.targets.len();

    match kind {
        EpisodeKind::Ballistic
        | EpisodeKind::CurvedAvoidance
        | EpisodeKind::MidFlightSwitch
        | EpisodeKind::MultiSubmovement
        | EpisodeKind::DiagonalCrossing => generate_positive(kind, layout, device, user, t0, n, rng),
        _ => generate_negative(kind, layout, device, user, t0, rng),
    }
}

fn generate_positive(
    kind: EpisodeKind,
    layout: LayoutScene,
    device: DeviceProfile,
    user: &UserProfile,
    t0: f64,
    n: usize,
    rng: &mut Rng,
) -> Episode {
    // Pick start and goal card according to positive class.
    let (start_idx, goal_idx) = match kind {
        EpisodeKind::DiagonalCrossing => {
            // Far corner-to-corner crossing across >= 3 intermediate cards.
            let flip_x = rng.f64() < 0.5;
            let flip_y = rng.f64() < 0.5;
            let r0 = if flip_y { layout.rows.saturating_sub(1) } else { 0 };
            let c0 = if flip_x { layout.cols.saturating_sub(1) } else { 0 };
            let r1 = if flip_y { 0 } else { layout.rows.saturating_sub(1) };
            let c1 = if flip_x { 0 } else { layout.cols.saturating_sub(1) };
            let s_idx = (r0 * layout.cols + c0).min(n - 1);
            let g_idx = (r1 * layout.cols + c1).min(n - 1);
            if s_idx == g_idx { (0, n - 1) } else { (s_idx, g_idx) }
        }
        _ => {
            let mut s = rng.usize(n);
            let mut g = rng.usize(n);
            for _ in 0..16 {
                if s != g && layout.targets[s].bounds.center().dist(layout.targets[g].bounds.center()) > 160.0 {
                    break;
                }
                s = rng.usize(n);
                g = rng.usize(n);
            }
            if s == g {
                g = (s + 1) % n;
            }
            (s, g)
        }
    };

    let start_pos = sample_aim_point(&layout.targets[start_idx], rng);
    let goal = layout.targets[goal_idx];
    let goal_pos = sample_aim_point(&goal, rng);
    let dist = start_pos.dist(goal_pos).max(40.0);

    // Trackpad clutching on long moves (> 450 px, 45% probability): mid-flight zero-velocity lift pause.
    let clutch = if device == DeviceProfile::TrackpadClutch && dist > 450.0 && rng.f64() < 0.45 {
        Some((rng.range(0.35, 0.58), rng.range(0.13, 0.24)))
    } else {
        None
    };

    let move_dur = fitts_duration(dist, goal.bounds.min_dim(), device, user, rng);
    let use_sigma_ln = rng.f64() < 0.65;
    let sl_mu = rng.range(-0.95, -0.55);
    let sl_sig = rng.range(0.28, 0.48);

    // Optional lateral curvature (wrist bias + Spivey/Song distractor avoidance arc).
    let disp = goal_pos - start_pos;
    let dir = disp.scale(1.0 / dist);
    let perp = Vec2::new(-dir.y, dir.x);
    let wrist_sagitta = 0.125 * dist * dist * (user.wrist_bias_c0 + user.wrist_bias_c1 * dir.x);
    let extra_arc = match kind {
        EpisodeKind::CurvedAvoidance => {
            let sign = if rng.f64() < 0.5 { 1.0 } else { -1.0 };
            sign * dist * rng.range(0.16, 0.34)
        }
        EpisodeKind::DiagonalCrossing => (rng.normal() * 0.04 * dist).clamp(-45.0, 45.0),
        _ => rng.normal() * 0.03 * dist,
    };
    let sagitta = (wrist_sagitta + extra_arc).clamp(-0.38 * dist, 0.38 * dist);

    // Mid-flight switch distractor A -> switch to goal B at s_star in [0.28, 0.65].
    let switch_info = if kind == EpisodeKind::MidFlightSwitch {
        let mut alt_idx = rng.usize(n);
        if alt_idx == goal_idx || alt_idx == start_idx {
            alt_idx = (goal_idx + 1) % n;
        }
        let alt_pos = sample_aim_point(&layout.targets[alt_idx], rng);
        let s_star = rng.range(0.28, 0.62);
        let is_dcom = rng.f64() < 0.5;
        Some((alt_pos, s_star, is_dcom))
    } else {
        None
    };

    // Multi-submovement overshoot/undershoot parameters.
    let sub_info = if kind == EpisodeKind::MultiSubmovement {
        let overshoot = rng.f64() < 0.55;
        let primary_frac = if overshoot { rng.range(1.08, 1.24) } else { rng.range(0.80, 0.92) };
        let lat_err = rng.normal() * 18.0;
        let p_mid = start_pos + disp.scale(primary_frac) + perp.scale(lat_err);
        let t_prim = move_dur * 0.72;
        let t_corr = rng.range(0.13, 0.22);
        Some((p_mid, t_prim, t_corr))
    } else {
        None
    };

    let motion_total = match (&sub_info, &switch_info, &clutch) {
        (Some((_, tp, tc)), _, Some((_, cp))) => tp + tc + cp,
        (Some((_, tp, tc)), _, None) => tp + tc,
        (None, Some(_), Some((_, cp))) => move_dur * 1.25 + cp,
        (None, Some(_), None) => move_dur * 1.25,
        (None, None, Some((_, cp))) => move_dur + cp,
        (None, None, None) => move_dur,
    };

    // Realistic verification dwell before MouseDown (40-260ms) + MouseDown->Click hold (60-125ms).
    let dwell_s = (user.base_dwell_s * (rng.normal() * 0.35).exp()).clamp(0.035, 0.280);
    let hold_s = rng.range(0.060, 0.125);
    let mousedown_rel = motion_total + dwell_s;
    let click_rel = mousedown_rel + hold_s;

    let ts = sample_timestamps(mousedown_rel, device, rng);
    let mut events = Vec::with_capacity(ts.len() + 3);
    let mut traversed = Vec::new();

    for &tr in &ts {
        // Apply optional mid-flight trackpad clutch freeze.
        let (eff_t, is_clutched) = if let Some((c_frac, c_dur)) = clutch {
            let c_start = c_frac * (motion_total - c_dur);
            if tr < c_start {
                (tr, false)
            } else if tr < c_start + c_dur {
                (c_start, true)
            } else {
                (tr - c_dur, false)
            }
        } else {
            (tr, false)
        };

        let raw_pos = if let Some((p_mid, tp, tc)) = sub_info {
            if eff_t <= tp {
                let u = (eff_t / tp).clamp(0.0, 1.0);
                let s = if use_sigma_ln { sigma_lognormal_progress(u, sl_mu, sl_sig) } else { min_jerk(u) };
                let d1 = p_mid - start_pos;
                start_pos + d1.scale(s) + perp.scale(sagitta * (core::f64::consts::PI * s).sin())
            } else {
                let u = ((eff_t - tp) / tc).clamp(0.0, 1.0);
                let s = min_jerk(u);
                p_mid + (goal_pos - p_mid).scale(s)
            }
        } else if let Some((alt_pos, s_star, is_dcom)) = switch_info {
            let dur_sw = motion_total - clutch.map_or(0.0, |(_, c)| c);
            let t_sw = s_star * dur_sw;
            if eff_t <= t_sw {
                let u = (eff_t / (dur_sw * 0.85)).clamp(0.0, 1.0);
                let s = min_jerk(u);
                start_pos + (alt_pos - start_pos).scale(s)
            } else {
                // Anchor where switch started and blend smoothly (cCoM) or dip-and-redirect (dCoM) to goal_pos.
                let u_at = (t_sw / (dur_sw * 0.85)).clamp(0.0, 1.0);
                let p_sw = start_pos + (alt_pos - start_pos).scale(min_jerk(u_at));
                let rem_u = ((eff_t - t_sw) / (dur_sw - t_sw).max(0.08)).clamp(0.0, 1.0);
                let s2 = if is_dcom {
                    // Brief dip + crisp re-acceleration onto true target.
                    let dip = ((rem_u - 0.12) / 0.88).clamp(0.0, 1.0);
                    min_jerk(dip)
                } else {
                    // Continuous cCoM Bezier bend.
                    min_jerk(rem_u)
                };
                let ctrl = if is_dcom { p_sw } else { p_sw + (alt_pos - p_sw).scale(0.35) };
                let omt = 1.0 - s2;
                Vec2::new(
                    omt * omt * p_sw.x + 2.0 * omt * s2 * ctrl.x + s2 * s2 * goal_pos.x,
                    omt * omt * p_sw.y + 2.0 * omt * s2 * ctrl.y + s2 * s2 * goal_pos.y,
                )
            }
        } else {
            let dur_m = motion_total - clutch.map_or(0.0, |(_, c)| c);
            let u = (eff_t / dur_m.max(0.05)).clamp(0.0, 1.0);
            let s = if use_sigma_ln { sigma_lognormal_progress(u, sl_mu, sl_sig) } else { min_jerk(u) };
            // Smooth sine-bell lateral arc (0 at endpoints, peak = sagitta at s = 0.5).
            let arc = sagitta * (core::f64::consts::PI * s).sin();
            start_pos + disp.scale(s) + perp.scale(arc)
        };

        // Add subtle tremor during verification dwell, and zero-motion pause during clutch.
        let pos = if is_clutched {
            apply_device_noise(raw_pos, DeviceProfile::Mouse125Hz, rng)
        } else if tr > motion_total {
            let dt_d = tr - motion_total;
            let trem = Vec2::new(
                0.8 * (core::f64::consts::TAU * 10.0 * dt_d).sin(),
                0.6 * (core::f64::consts::TAU * 9.3 * dt_d).cos(),
            );
            apply_device_noise(goal_pos + trem, device, rng)
        } else {
            apply_device_noise(raw_pos, device, rng)
        };

        // Track intermediate cards crossed en-route (excluding start and goal).
        for t in &layout.targets {
            if t.id != goal.id
                && t.id != layout.targets[start_idx].id
                && t.bounds.contains(pos)
                && !traversed.contains(&t.id)
            {
                traversed.push(t.id);
            }
        }

        events.push(SimEvent::Move { t_s: t0 + tr, pos, scroll_vel_px_s: 0.0, scroll_dy: 0.0, newly_revealed: false });
    }

    let final_pos = goal_pos;
    events.push(SimEvent::MouseDown { t_s: t0 + mousedown_rel, pos: final_pos });
    events.push(SimEvent::Click { t_s: t0 + click_rel, target_id: goal.id });

    Episode {
        kind,
        layout,
        device,
        clicked_target: Some(goal.id),
        mousedown_s: Some(t0 + mousedown_rel),
        click_s: Some(t0 + click_rel),
        traversed_intermediates: traversed,
        events,
    }
}

fn generate_negative(
    kind: EpisodeKind,
    layout: LayoutScene,
    device: DeviceProfile,
    user: &UserProfile,
    t0: f64,
    rng: &mut Rng,
) -> Episode {
    let n = layout.targets.len();
    let mut events = Vec::new();

    match kind {
        EpisodeKind::ReadingScan => {
            // Horizontal shelf-scanning sweeps at 160-480 px/s across a row with brief pauses, no click.
            let row = rng.usize(layout.rows.max(1));
            let first = (row * layout.cols).min(n - 1);
            let y_base = layout.targets[first].bounds.center().y + rng.range(-18.0, 18.0);
            let x_start = 60.0;
            let x_end = layout.viewport_w - 60.0;
            let speed = rng.range(160.0, 440.0);
            let dur = ((x_end - x_start) / speed).clamp(1.0, 2.4);
            let ts = sample_timestamps(dur, device, rng);
            let pause_u = rng.range(0.35, 0.65);
            for &tr in &ts {
                let u = tr / dur;
                // Mild sinusoidal horizontal wave + brief reading slowdown (not a sharp stop).
                let slow_u = u - 0.03 * (core::f64::consts::TAU * (u - pause_u)).sin();
                let x = x_start + (x_end - x_start) * slow_u.clamp(0.0, 1.0);
                let y = y_base + 7.0 * (core::f64::consts::TAU * 1.4 * tr).sin();
                events.push(SimEvent::Move {
                    t_s: t0 + tr,
                    pos: apply_device_noise(Vec2::new(x, y), device, rng),
                    scroll_vel_px_s: 0.0,
                    scroll_dy: 0.0,
                    newly_revealed: false,
                });
            }
        }
        EpisodeKind::ChromeExit => {
            // Ballistic sweep starting inside lower grid heading straight up to top bar (y < 68) or right scrollbar.
            let start_idx = n.saturating_sub(1).saturating_sub(rng.usize(layout.cols.min(n)));
            let p0 = sample_aim_point(&layout.targets[start_idx], rng);
            let to_top = rng.f64() < 0.72;
            let p1 = if to_top {
                Vec2::new(rng.range(120.0, layout.viewport_w - 120.0), rng.range(12.0, 52.0))
            } else {
                Vec2::new(layout.viewport_w - rng.range(2.0, 10.0), rng.range(120.0, layout.viewport_h - 120.0))
            };
            let dur = rng.range(0.24, 0.48) / user.speed_mult;
            let ts = sample_timestamps(dur, device, rng);
            for &tr in &ts {
                let u = (tr / dur).clamp(0.0, 1.0);
                let s = min_jerk(u);
                let pos = p0 + (p1 - p0).scale(s);
                events.push(SimEvent::Move {
                    t_s: t0 + tr,
                    pos: apply_device_noise(pos, device, rng),
                    scroll_vel_px_s: 0.0,
                    scroll_dy: 0.0,
                    newly_revealed: false,
                });
            }
            if rng.f64() < 0.5 {
                events.push(SimEvent::Exit { t_s: t0 + dur + 0.01 });
            }
        }
        EpisodeKind::ScrollUnderCursor => {
            // Stationary / micro-drifting cursor while wheel/trackpad scroll shifts cards beneath + spring settle.
            let anchor = layout.targets[rng.usize(n)].bounds.center();
            let dur = 1.15;
            let mut t = 0.0;
            let mut scroll_dy = 0.0;
            let mut scroll_vel = 0.0;
            let mut next_wheel = 0.04;
            while t <= dur {
                if t >= next_wheel && t <= 0.68 {
                    let imp = rng.range(85.0, 140.0);
                    scroll_vel = (scroll_vel + imp * 4.2).min(950.0);
                    events.push(SimEvent::Scroll(ScrollInput {
                        now_s: t0 + t,
                        delta_x: 0.0,
                        delta_y: imp,
                        is_precise: device == DeviceProfile::TrackpadClutch,
                        is_touch: false,
                        scroll_velocity_px_s: scroll_vel,
                    }));
                    next_wheel += rng.range(0.055, 0.115);
                }
                // Critically damped spring decay of scroll velocity (~300ms settle).
                scroll_dy -= scroll_vel * 0.016;
                scroll_vel *= (-0.016 / 0.14_f64).exp();
                let jitter = Vec2::new(rng.normal() * 0.6, rng.normal() * 0.6);
                events.push(SimEvent::Move {
                    t_s: t0 + t,
                    pos: anchor + jitter,
                    scroll_vel_px_s: scroll_vel,
                    scroll_dy,
                    newly_revealed: t >= 0.04,
                });
                t += 0.016;
            }
        }
        EpisodeKind::ParkedTremor => {
            // Stationary on a card with 8-12 Hz physiological tremor (1-5 px p2p) + occasional desk micro-bump.
            let anchor = layout.targets[rng.usize(n)].bounds.center();
            let freq = rng.range(8.0, 12.0);
            let amp = rng.range(0.8, 2.8);
            let dur = 1.2;
            let ts = sample_timestamps(dur, device, rng);
            let bump_t = rng.range(0.4, 0.85);
            for &tr in &ts {
                let tx = amp * (core::f64::consts::TAU * freq * tr).sin();
                let ty = 0.8 * amp * (core::f64::consts::TAU * (freq * 1.07) * tr + 0.9).cos();
                let bump = if (tr - bump_t).abs() < 0.025 { 2.5 } else { 0.0 };
                let pos = Vec2::new(anchor.x + tx + bump, anchor.y + ty);
                events.push(SimEvent::Move {
                    t_s: t0 + tr,
                    pos: apply_device_noise(pos, device, rng),
                    scroll_vel_px_s: 0.0,
                    scroll_dy: 0.0,
                    newly_revealed: false,
                });
            }
        }
        EpisodeKind::ViolentShake => {
            // #37 violent shake test: rapid back-and-forth erratic shaking across cards (+/- 55..95 px at ~15-22 Hz).
            let anchor = layout.targets[rng.usize(n)].bounds.center();
            let amp_x = rng.range(55.0, 95.0);
            let amp_y = rng.range(20.0, 45.0);
            let freq = rng.range(14.0, 21.0);
            let dur = 0.85;
            let ts = sample_timestamps(dur, device, rng);
            for &tr in &ts {
                let x = anchor.x + amp_x * (core::f64::consts::TAU * freq * tr).sin();
                let y = anchor.y + amp_y * (core::f64::consts::TAU * (freq * 0.73) * tr).cos();
                events.push(SimEvent::Move {
                    t_s: t0 + tr,
                    pos: apply_device_noise(Vec2::new(x, y), device, rng),
                    scroll_vel_px_s: 0.0,
                    scroll_dy: 0.0,
                    newly_revealed: false,
                });
            }
        }
        EpisodeKind::HoverNoClick => {
            // Window shopping: genuine move onto a card + 180-650ms dwell + smooth departure without click.
            let s_idx = rng.usize(n);
            let mut h_idx = rng.usize(n);
            if h_idx == s_idx {
                h_idx = (s_idx + 1) % n;
            }
            let p0 = sample_aim_point(&layout.targets[s_idx], rng);
            let p1 = sample_aim_point(&layout.targets[h_idx], rng);
            let p2 = Vec2::new(rng.range(80.0, layout.viewport_w - 80.0), rng.range(180.0, layout.viewport_h - 80.0));
            let t_in = fitts_duration(p0.dist(p1), layout.targets[h_idx].bounds.min_dim(), device, user, rng);
            let t_dwell = rng.range(0.18, 0.55);
            let t_out = rng.range(0.25, 0.45);
            let total = t_in + t_dwell + t_out;
            let ts = sample_timestamps(total, device, rng);
            for &tr in &ts {
                let pos = if tr <= t_in {
                    p0 + (p1 - p0).scale(min_jerk(tr / t_in))
                } else if tr <= t_in + t_dwell {
                    let dt = tr - t_in;
                    p1 + Vec2::new(
                        1.1 * (core::f64::consts::TAU * 9.0 * dt).sin(),
                        0.7 * (core::f64::consts::TAU * 8.5 * dt).cos(),
                    )
                } else {
                    p1 + (p2 - p1).scale(min_jerk((tr - t_in - t_dwell) / t_out))
                };
                events.push(SimEvent::Move {
                    t_s: t0 + tr,
                    pos: apply_device_noise(pos, device, rng),
                    scroll_vel_px_s: 0.0,
                    scroll_dy: 0.0,
                    newly_revealed: false,
                });
            }
        }
        _ => unreachable!(),
    }

    Episode {
        kind,
        layout,
        device,
        clicked_target: None,
        mousedown_s: None,
        click_s: None,
        traversed_intermediates: Vec::new(),
        events,
    }
}

/// Generate a balanced deterministic corpus grouped into sequential multi-trial user sessions
/// (so online per-user adaptation & wrist-arc compensation are honestly tested across 40-trial sessions).
pub fn generate_corpus(
    base_seed: u64,
    layouts: &[LayoutKind],
    devices: &[DeviceProfile],
    n_sessions: usize,
    trials_per_session: usize,
) -> Vec<Vec<Episode>> {
    let mut rng = Rng::from_seed(base_seed);
    let mut sessions = Vec::with_capacity(n_sessions);

    for _ in 0..n_sessions {
        let user = UserProfile::sample(&mut rng);
        let device = devices[rng.usize(devices.len())];
        let mut session = Vec::with_capacity(trials_per_session);
        let mut t_cursor = 1.0;

        for trial in 0..trials_per_session {
            let layout_kind = layouts[rng.usize(layouts.len())];
            // 52% positives across all 5 classes, 48% negatives across all 6 classes (realistic dense browsing).
            let kind = if trial % 2 == 0 {
                EpisodeKind::POSITIVES[rng.usize(EpisodeKind::POSITIVES.len())]
            } else {
                EpisodeKind::NEGATIVES[rng.usize(EpisodeKind::NEGATIVES.len())]
            };
            let ep = generate_episode(kind, layout_kind, device, &user, t_cursor, &mut rng);
            let last_t = match ep.events.last() {
                Some(SimEvent::Move { t_s, .. })
                | Some(SimEvent::MouseDown { t_s, .. })
                | Some(SimEvent::Click { t_s, .. })
                | Some(SimEvent::Exit { t_s }) => *t_s,
                Some(SimEvent::Scroll(s)) => s.now_s,
                None => t_cursor,
            };
            t_cursor = last_t + 0.60; // Clean inter-trial pause (> 150ms stroke reset)
            session.push(ep);
        }
        sessions.push(session);
    }

    sessions
}
