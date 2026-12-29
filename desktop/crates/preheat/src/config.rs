//! Public types, geometry primitives, and calibrated configuration for `polarity-preheat`.

/// Maximum number of visible candidate targets scored per frame without heap allocation.
pub const MAX_TARGETS: usize = 128;

/// Number of onset-anchored arrival-time quadrature horizons.
pub const HORIZON_COUNT: usize = 5;

/// Number of continuous-time latent pointer regimes.
pub const REGIME_COUNT: usize = 7;

/// Number of shared online-adapted McFadden conditional logit parameters.
pub const ADAPT_DIM: usize = 7;

/// Stable identifier of a visible UI card/target.
pub type TargetId = u64;

/// 2D vector in unscaled logical window pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    #[inline]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    #[inline]
    pub fn scale(self, s: f64) -> Self {
        Self { x: self.x * s, y: self.y * s }
    }

    #[inline]
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y
    }

    #[inline]
    pub fn cross(self, other: Self) -> f64 {
        self.x * other.y - self.y * other.x
    }

    #[inline]
    pub fn norm_sq(self) -> f64 {
        self.dot(self)
    }

    #[inline]
    pub fn norm(self) -> f64 {
        self.norm_sq().sqrt()
    }

    #[inline]
    pub fn dist(self, other: Self) -> f64 {
        (self - other).norm()
    }

    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl core::ops::Add for Vec2 {
    type Output = Self;

    #[inline]
    fn add(self, other: Self) -> Self {
        Self { x: self.x + other.x, y: self.y + other.y }
    }
}

impl core::ops::Sub for Vec2 {
    type Output = Self;

    #[inline]
    fn sub(self, other: Self) -> Self {
        Self { x: self.x - other.x, y: self.y - other.y }
    }
}

/// Axis-aligned rectangle in unscaled logical window pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    #[inline]
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    #[inline]
    pub fn right(self) -> f64 {
        self.x + self.w
    }

    #[inline]
    pub fn bottom(self) -> f64 {
        self.y + self.h
    }

    #[inline]
    pub fn center(self) -> Vec2 {
        Vec2::new(self.x + 0.5 * self.w, self.y + 0.5 * self.h)
    }

    #[inline]
    pub fn min_dim(self) -> f64 {
        self.w.min(self.h).max(1.0)
    }

    #[inline]
    pub fn contains(self, p: Vec2) -> bool {
        p.x >= self.x && p.x <= self.right() && p.y >= self.y && p.y <= self.bottom()
    }

    /// Shortest Euclidean distance from point `p` to the rectangle (0 if inside).
    #[inline]
    pub fn distance_to_point(self, p: Vec2) -> f64 {
        let dx = if p.x < self.x {
            self.x - p.x
        } else if p.x > self.right() {
            p.x - self.right()
        } else {
            0.0
        };
        let dy = if p.y < self.y {
            self.y - p.y
        } else if p.y > self.bottom() {
            p.y - self.bottom()
        } else {
            0.0
        };
        (dx * dx + dy * dy).sqrt()
    }

    /// Ray-box entry and exit distances along unit direction `dir` starting at `origin`.
    /// Returns `(d_entry, d_exit)` clamped to `>= 0.0` if the forward ray intersects the box.
    #[inline]
    pub fn ray_entry_exit(self, origin: Vec2, dir: Vec2) -> Option<(f64, f64)> {
        let mut t_min = f64::NEG_INFINITY;
        let mut t_max = f64::INFINITY;

        if dir.x.abs() < 1e-12 {
            if origin.x < self.x || origin.x > self.right() {
                return None;
            }
        } else {
            let inv = 1.0 / dir.x;
            let mut t1 = (self.x - origin.x) * inv;
            let mut t2 = (self.right() - origin.x) * inv;
            if t1 > t2 {
                core::mem::swap(&mut t1, &mut t2);
            }
            t_min = t_min.max(t1);
            t_max = t_max.min(t2);
        }

        if dir.y.abs() < 1e-12 {
            if origin.y < self.y || origin.y > self.bottom() {
                return None;
            }
        } else {
            let inv = 1.0 / dir.y;
            let mut t1 = (self.y - origin.y) * inv;
            let mut t2 = (self.bottom() - origin.y) * inv;
            if t1 > t2 {
                core::mem::swap(&mut t1, &mut t2);
            }
            t_min = t_min.max(t1);
            t_max = t_max.min(t2);
        }

        if t_max >= t_min.max(0.0) { Some((t_min.max(0.0), t_max.max(0.0))) } else { None }
    }
}

/// Candidate UI target currently painted in the viewport.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Target {
    pub id: TargetId,
    pub bounds: Rect,
    /// True if resolving metadata requires AniList GraphQL (strictly forbidden for speculative network work).
    pub is_anilist_only: bool,
    /// True if Tier-1 assets are already warm on disk/cache.
    pub is_cached_t1: bool,
    /// True if Tier-2 assets are already decoded in memory.
    pub is_cached_t2: bool,
    /// True if the card entered the viewport during or right after a scroll burst.
    pub newly_revealed: bool,
}

/// Inferred pointing device class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeviceClass {
    #[default]
    Mouse,
    Trackpad,
}

/// Latent continuous-time pointer regime.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(usize)]
pub enum Regime {
    #[default]
    Idle = 0,
    ScrollRiding = 1,
    ChromeExit = 2,
    ReadingTracer = 3,
    ExploratoryScan = 4,
    BallisticApproach = 5,
    TerminalHoming = 6,
}

impl Regime {
    pub const ALL: [Self; REGIME_COUNT] = [
        Self::Idle,
        Self::ScrollRiding,
        Self::ChromeExit,
        Self::ReadingTracer,
        Self::ExploratoryScan,
        Self::BallisticApproach,
        Self::TerminalHoming,
    ];

    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::ScrollRiding => "Scroll",
            Self::ChromeExit => "Chrome",
            Self::ReadingTracer => "Reading",
            Self::ExploratoryScan => "Scan",
            Self::BallisticApproach => "Ballistic",
            Self::TerminalHoming => "Homing",
        }
    }
}

/// Monotonic speculative preheat tier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    #[default]
    None = 0,
    T0Local = 1,
    T1Warm = 2,
    T2Commit = 3,
}

/// Explicit reason why speculative dispatches are suppressed on a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuppressReason {
    Quiescent,
    Resizing,
    Occluded,
    Unfocused,
    ButtonHeld,
    ScrollCooldown,
    ShakeErratic,
    FrameJank,
    RateLimited,
    RamBudget,
    DecoderBusy,
    GamepadRepeat,
}

impl SuppressReason {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Quiescent => "Quiescent",
            Self::Resizing => "Resizing",
            Self::Occluded => "Occluded",
            Self::Unfocused => "Unfocused",
            Self::ButtonHeld => "Dragging",
            Self::ScrollCooldown => "Scroll",
            Self::ShakeErratic => "Shake",
            Self::FrameJank => "Jank",
            Self::RateLimited => "RateLimit",
            Self::RamBudget => "RamCap",
            Self::DecoderBusy => "DecoderBusy",
            Self::GamepadRepeat => "Gamepad",
        }
    }
}

/// Per-frame host state passed into `PreheatEngine::on_mouse_move`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputFrame {
    /// Monotonic timestamp in seconds.
    pub now_s: f64,
    /// Viewport width in logical pixels.
    pub viewport_w: f64,
    /// Viewport height in logical pixels.
    pub viewport_h: f64,
    /// True while window is resizing (`store.is_resizing()`).
    pub is_resizing: bool,
    /// True when a sheet, modal, player, or menu covers the card grid.
    pub is_occluded: bool,
    /// True when the application window is active/focused.
    pub is_focused: bool,
    /// True when a mouse button is currently held down (dragging).
    pub button_held: bool,
    /// Current scroll spring velocity magnitude in logical px/s.
    pub scroll_velocity_px_s: f64,
    /// Number of currently loading visible viewport pictures.
    pub visible_loading_count: u32,
    /// Available image decoder semaphore permits (`Pictures::decoder_headroom`).
    pub decoder_headroom: u32,
    /// Ratio `speculative_ram_bytes / speculative_ram_budget` in `[0.0, +inf)`.
    pub spec_ram_ratio: f64,
    /// True if upstream metadata provider recently returned HTTP 429.
    pub is_rate_limited: bool,
    /// True if recent frame time exceeded 1.5x refresh interval.
    pub frame_jank: bool,
    /// Currently held speculative BGRA bytes (reported to HUD overlay).
    pub held_bytes: usize,
}

impl Default for InputFrame {
    fn default() -> Self {
        Self {
            now_s: 0.0,
            viewport_w: 1280.0,
            viewport_h: 820.0,
            is_resizing: false,
            is_occluded: false,
            is_focused: true,
            button_held: false,
            scroll_velocity_px_s: 0.0,
            visible_loading_count: 0,
            decoder_headroom: 4,
            spec_ram_ratio: 0.0,
            is_rate_limited: false,
            frame_jank: false,
            held_bytes: 0,
        }
    }
}

/// Scroll event metadata ingested by `PreheatEngine::on_scroll`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollInput {
    pub now_s: f64,
    pub delta_x: f64,
    pub delta_y: f64,
    /// True for continuous pixel scrolling (trackpad/precision), false for discrete wheel lines.
    pub is_precise: bool,
    /// True for touchscreen pan events.
    pub is_touch: bool,
    /// Active scroll spring speed in px/s if known.
    pub scroll_velocity_px_s: f64,
}

/// Side-effect command emitted by the scheduler for the host UI/Store to execute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Trigger { id: TargetId, tier: Tier, prob: f64, eta_s: f64 },
    Touch { id: TargetId, tier: Tier },
    Cancel { id: TargetId, from: Tier },
}

/// Posterior probability, arrival ETA, and active preheat tier for a candidate target.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TargetPosterior {
    pub id: TargetId,
    pub prob: f64,
    pub eta_s: f64,
    pub active_tier: Tier,
}

/// Stack-allocated output of a single engine step.
#[derive(Clone, Copy, Debug)]
pub struct StepOutput {
    pub p_null: f64,
    pub regime: Regime,
    pub suppressed: Option<SuppressReason>,
    pub device: DeviceClass,
    pub top1: Option<TargetPosterior>,
    pub top2: Option<TargetPosterior>,
    pub actions: [Option<Action>; 6],
    pub action_len: usize,
}

impl Default for StepOutput {
    fn default() -> Self {
        Self {
            p_null: 1.0,
            regime: Regime::Idle,
            suppressed: None,
            device: DeviceClass::Mouse,
            top1: None,
            top2: None,
            actions: [None; 6],
            action_len: 0,
        }
    }
}

impl StepOutput {
    #[inline]
    pub fn push_action(&mut self, action: Action) {
        if self.action_len < self.actions.len() {
            self.actions[self.action_len] = Some(action);
            self.action_len += 1;
        }
    }

    #[inline]
    pub fn iter_actions(&self) -> impl Iterator<Item = Action> + '_ {
        self.actions[..self.action_len].iter().copied().flatten()
    }
}

/// Closed-form 2D landing covariance ellipse (1-sigma / 90%-contour scaled in UI).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ellipse2D {
    pub cx: f64,
    pub cy: f64,
    pub semi_major: f64,
    pub semi_minor: f64,
    pub angle_rad: f64,
}

/// Per-card visual status for the optional debug overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CardStatus {
    #[default]
    Idle,
    Fetching,
    Ready,
    HitSaved(u32),
    Wasted,
}

/// Visual summary for a single top candidate card in the debug overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ForecastCard {
    pub id: TargetId,
    pub bounds: Rect,
    pub prob: f64,
    pub eta_s: f64,
    pub tier: Tier,
    pub status: CardStatus,
}

/// Live bottom-left HUD telemetry exported only when the overlay is enabled.
#[derive(Clone, Copy, Debug)]
pub struct HudStats {
    pub hits: u32,
    pub misses: u32,
    pub wasted: u32,
    pub saved_last_ms: u32,
    pub saved_total_ms: u64,
    pub held_bytes: usize,
    pub regime: Regime,
    pub suppressed: Option<SuppressReason>,
    pub device: DeviceClass,
    pub p_null: f64,
    pub sparkline: [f32; 24],
    pub sparkline_len: usize,
}

impl Default for HudStats {
    fn default() -> Self {
        Self {
            hits: 0,
            misses: 0,
            wasted: 0,
            saved_last_ms: 0,
            saved_total_ms: 0,
            held_bytes: 0,
            regime: Regime::Idle,
            suppressed: None,
            device: DeviceClass::Mouse,
            p_null: 1.0,
            sparkline: [0.0; 24],
            sparkline_len: 0,
        }
    }
}

/// Stack-allocated visual forecast snapshot for the toggleable debug overlay.
#[derive(Clone, Copy, Debug)]
pub struct VisualForecast {
    pub trail: [Vec2; 16],
    pub trail_len: usize,
    pub waypoints: [Vec2; 8],
    pub waypoints_len: usize,
    pub landing: Option<Ellipse2D>,
    pub cards: [Option<ForecastCard>; 8],
    pub card_len: usize,
    pub hud: HudStats,
}

impl Default for VisualForecast {
    fn default() -> Self {
        Self {
            trail: [Vec2::ZERO; 16],
            trail_len: 0,
            waypoints: [Vec2::ZERO; 8],
            waypoints_len: 0,
            landing: None,
            cards: [None; 8],
            card_len: 0,
            hud: HudStats::default(),
        }
    }
}

/// Ablation & feature toggle switches for offline shootouts and runtime control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureFlags {
    /// False = Theorem A (Single-KF CV-BD, default); True = Theorem B (Critically-Damped ERV-BD).
    pub use_erv_bridge: bool,
    /// Enable Lee's General Tau-Dot braking sufficiency ratio & submovement homing gate.
    pub use_tau_gate: bool,
    /// Enable Exponentially Fading Memory (EFM) path signature residual features.
    pub use_efm_signatures: bool,
    /// Include depth-3 EFM irreps (`v_3s`, `I_3b`, `q_3`); when false, uses depth-2 only.
    pub efm_depth3: bool,
    /// Enable 7-regime continuous-time HMM prior & quiescent fast-path.
    pub use_regime_hmm: bool,
    /// Enable session-local online Bayesian adaptation & kinematic normalization.
    pub use_online_adapt: bool,
    /// Enable Top-2 hedging in Tier-1 MSPRT scheduler.
    pub use_top2_hedge: bool,
    /// Enable learned personal wrist-arc bias compensation.
    pub use_wrist_arc_comp: bool,
    /// False = throttle full K-card scoring to `<= 125 Hz` (8 ms); True = score every mouse event.
    pub score_every_event: bool,
}

impl Default for FeatureFlags {
    fn default() -> Self {
        Self {
            use_erv_bridge: false,
            use_tau_gate: true,
            use_efm_signatures: true,
            efm_depth3: false,
            use_regime_hmm: true,
            use_online_adapt: true,
            use_top2_hedge: false,
            use_wrist_arc_comp: false,
            score_every_event: false,
        }
    }
}

/// Master configuration with physically grounded parameters (units: px, s, rad).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreheatConfig {
    pub flags: FeatureFlags,
    /// Minimum scoring interval in seconds when `score_every_event == false` (default 8 ms = 125 Hz).
    pub score_interval_s: f64,
    /// Micro-burst coalesce threshold in seconds (default 0.5 ms).
    pub coalesce_dt_s: f64,
    /// Inter-event pause triggering stroke reset in seconds (default 150 ms).
    pub stroke_reset_dt_s: f64,
    /// Morrison filter time constant for mouse (s) and trackpad (s).
    pub tau_filter_mouse_s: f64,
    pub tau_filter_trackpad_s: f64,
    /// Regularization speed `v_eps` in px/s for Frenet & braking sufficiency ratio.
    pub v_eps_px_s: f64,
    /// CV-Bridge process noise intensity `sigma_cv` in px/s^(3/2).
    pub sigma_cv: f64,
    /// Critically-damped ERV-Bridge natural frequency `omega` in rad/s (Theorem B).
    pub erv_omega: f64,
    /// Resting IOU-KF drag `rho_rest` (1/s) and process noise `sigma_rest` (px/s^(3/2)).
    pub rho_rest: f64,
    pub sigma_rest: f64,
    /// Uninformative initial velocity prior std (px/s) for CV/ERV bridge and `H0_free`.
    pub sigma_v0_free: f64,
    /// Tight initial velocity prior std (px/s) for `H0_rest`.
    pub sigma_v0_rest: f64,
    /// Terminal stop velocity tolerance `sigma_v_T` in px/s.
    pub sigma_v_term: f64,
    /// Observation jitter std (px) for mouse and trackpad.
    pub sigma_jit_mouse: f64,
    pub sigma_jit_trackpad: f64,
    /// Onset-anchored non-uniform arrival-time horizon grid (s) and trapezoidal weights (s).
    pub horizon_grid_s: [f64; HORIZON_COUNT],
    pub horizon_weights_s: [f64; HORIZON_COUNT],
    /// Fitts log-normal duration prior parameters: `a` (s), `b` (s/bit), `sigma_T`.
    pub fitts_a_s: f64,
    pub fitts_b_s: f64,
    pub fitts_sigma_t: f64,
    /// OS pointer acceleration factor `gamma_os` for braking sufficiency envelope.
    pub gamma_os: f64,
    /// Initial conditional logit weights `[w_bridge, w_tau, w_efm, w_homing, w_hmm, b_null, w_null_sig]`.
    pub initial_weights: [f64; ADAPT_DIM],
    /// Tier-0, Tier-1, Tier-2 base activation probability thresholds.
    pub t0_prob_on: f64,
    pub t0_p_null_max: f64,
    pub t1_prob_on: f64,
    pub t1_p_null_max: f64,
    pub t1_top2_sum_min: f64,
    pub t1_top2_second_min: f64,
    pub t1_keff_max: f64,
    pub t2_prob_on: f64,
    pub t2_p_null_max: f64,
    pub t2_log_margin_min: f64,
    pub t2_h_norm_max: f64,
    /// Schmitt hysteresis cancellation drop (`theta_cancel = theta_on - hysteresis_band`).
    pub hysteresis_band: f64,
    /// Confirm-to-cancel dwell time (s) and post-cancel cooldown (s).
    pub cancel_dwell_s: f64,
    pub cancel_cooldown_s: f64,
    /// Typical Tier-1 and Tier-2 load latencies (s) used for OSLA horizon CDF gating.
    pub latency_t1_s: f64,
    pub latency_t2_s: f64,
    /// Top chrome bar height (px) and right scrollbar strip width (px) for chrome-sink prior.
    pub chrome_top_px: f64,
    pub chrome_right_px: f64,
    /// Maximum concurrent active T0, T1, T2 preheat slots.
    pub max_t0_slots: usize,
    pub max_t1_slots: usize,
    pub max_t2_slots: usize,
}

impl Default for PreheatConfig {
    fn default() -> Self {
        Self {
            flags: FeatureFlags::default(),
            score_interval_s: 0.008,
            coalesce_dt_s: 0.0005,
            stroke_reset_dt_s: 0.150,
            tau_filter_mouse_s: 0.025,
            tau_filter_trackpad_s: 0.032,
            v_eps_px_s: 25.0,
            sigma_cv: 2050.0,
            erv_omega: 4.5,
            rho_rest: 12.0,
            sigma_rest: 40.0,
            sigma_v0_free: 2000.0,
            sigma_v0_rest: 20.0,
            sigma_v_term: 50.0,
            sigma_jit_mouse: 0.35,
            sigma_jit_trackpad: 1.20,
            horizon_grid_s: [0.10, 0.20, 0.35, 0.55, 1.05],
            horizon_weights_s: [0.05, 0.125, 0.175, 0.35, 0.25],
            fitts_a_s: 0.12,
            fitts_b_s: 0.14,
            fitts_sigma_t: 0.45,
            gamma_os: 1.25,
            initial_weights: [1.10, 0.85, 0.15, 1.35, 1.35, 0.20, 1.05],
            t0_prob_on: 0.15,
            t0_p_null_max: 0.70,
            t1_prob_on: 0.50,
            t1_p_null_max: 0.32,
            t1_top2_sum_min: 0.60,
            t1_top2_second_min: 0.22,
            t1_keff_max: 2.4,
            t2_prob_on: 0.80,
            t2_p_null_max: 0.20,
            t2_log_margin_min: 0.79,
            t2_h_norm_max: 0.48,
            hysteresis_band: 0.18,
            cancel_dwell_s: 0.032,
            cancel_cooldown_s: 0.300,
            latency_t1_s: 0.160,
            latency_t2_s: 0.320,
            chrome_top_px: 68.0,
            chrome_right_px: 15.0,
            max_t0_slots: 4,
            max_t1_slots: 2,
            max_t2_slots: 1,
        }
    }
}

/// Numerically stable logistic sigmoid.
#[inline]
pub fn sigmoid(x: f64) -> f64 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let ex = x.exp();
        ex / (1.0 + ex)
    }
}

/// Clamped logit `ln(p / (1 - p))`.
#[inline]
pub fn logit(p: f64) -> f64 {
    let pc = p.clamp(1e-6, 1.0 - 1e-6);
    (pc / (1.0 - pc)).ln()
}

/// Numerically stable `log(exp(a) + exp(b))`.
#[inline]
pub fn logsumexp2(a: f64, b: f64) -> f64 {
    if a == f64::NEG_INFINITY {
        return b;
    }
    if b == f64::NEG_INFINITY {
        return a;
    }
    let m = a.max(b);
    m + ((a - m).exp() + (b - m).exp()).ln()
}

/// Numerically stable `log(sum_i exp(xs[i]))`.
#[inline]
pub fn logsumexp_slice(xs: &[f64]) -> f64 {
    let mut m = f64::NEG_INFINITY;
    for &x in xs {
        if x > m {
            m = x;
        }
    }
    if !m.is_finite() {
        return f64::NEG_INFINITY;
    }
    let mut sum = 0.0;
    for &x in xs {
        if x.is_finite() {
            sum += (x - m).exp();
        }
    }
    if sum <= 0.0 { f64::NEG_INFINITY } else { m + sum.ln() }
}

/// Clamp to finite range, replacing NaN/Inf with `fallback`.
#[inline]
pub fn sanitize(x: f64, lo: f64, hi: f64, fallback: f64) -> f64 {
    if x.is_finite() { x.clamp(lo, hi) } else { fallback }
}
