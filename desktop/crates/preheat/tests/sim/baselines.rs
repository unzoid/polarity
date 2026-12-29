//! Head-to-head predictor interface + Baselines B0, B1, B2 and `PreheatEngine` adapter.

use polarity_preheat::{
    Action, InputFrame, PreheatConfig, PreheatEngine, ScrollInput, Target, TargetId, TargetPosterior, Tier, Vec2,
};

/// Unified predictor output for fair head-to-head evaluation.
#[derive(Clone, Debug, Default)]
pub struct PredictStep {
    pub p_null: f64,
    pub posteriors: Vec<TargetPosterior>,
    pub actions: Vec<Action>,
}

/// Common interface shared by B0, B1, B2, and `PreheatEngine` variants.
pub trait Predictor {
    fn reset_session(&mut self);
    fn on_move(&mut self, pos: Vec2, frame: &InputFrame, targets: &[Target]) -> PredictStep;
    fn on_scroll(&mut self, scroll: ScrollInput);
    fn on_mouse_down(&mut self, pos: Vec2, now_s: f64, targets: &[Target]) -> Option<Action>;
    fn on_mouse_exit(&mut self, now_s: f64) -> Vec<Action>;
    fn on_click_outcome(&mut self, clicked_id: TargetId, now_s: f64, saved_ms: u32);
    fn on_preheat_expired(&mut self, expired_id: TargetId, now_s: f64);
}

/// Adapter for `polarity_preheat::PreheatEngine`.
pub struct PreheatAdapter {
    pub engine: PreheatEngine,
    pub cfg: PreheatConfig,
}

impl PreheatAdapter {
    pub fn new(cfg: PreheatConfig) -> Self {
        Self { engine: PreheatEngine::new(cfg), cfg }
    }
}

impl Predictor for PreheatAdapter {
    fn reset_session(&mut self) {
        self.engine = PreheatEngine::new(self.cfg);
    }

    fn on_move(&mut self, pos: Vec2, frame: &InputFrame, targets: &[Target]) -> PredictStep {
        let out = self.engine.on_mouse_move(pos, frame, targets);
        PredictStep {
            p_null: out.p_null,
            posteriors: self.engine.score_distribution().to_vec(),
            actions: out.iter_actions().collect(),
        }
    }

    fn on_scroll(&mut self, scroll: ScrollInput) {
        self.engine.on_scroll(scroll);
    }

    fn on_mouse_down(&mut self, pos: Vec2, now_s: f64, targets: &[Target]) -> Option<Action> {
        self.engine.on_mouse_down(pos, now_s, targets)
    }

    fn on_mouse_exit(&mut self, now_s: f64) -> Vec<Action> {
        self.engine.on_mouse_exit(now_s).iter_actions().collect()
    }

    fn on_click_outcome(&mut self, clicked_id: TargetId, now_s: f64, saved_ms: u32) {
        self.engine.on_click_outcome(clicked_id, now_s, saved_ms);
    }

    fn on_preheat_expired(&mut self, expired_id: TargetId, now_s: f64) {
        self.engine.on_preheat_expired(expired_id, now_s);
    }
}

// ============================================================================
// Baseline 0: Current Polarity (`card.rs:41` static 120 ms hover timer)
// ============================================================================

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct Baseline0Hover120ms {
    hovered: Option<TargetId>,
    enter_s: f64,
    fired: bool,
}

impl Predictor for Baseline0Hover120ms {
    fn reset_session(&mut self) {
        *self = Self::default();
    }

    fn on_move(&mut self, pos: Vec2, frame: &InputFrame, targets: &[Target]) -> PredictStep {
        let cur = targets.iter().find(|t| t.bounds.contains(pos)).map(|t| t.id);
        let mut actions = Vec::new();
        if cur != self.hovered {
            if let Some(prev) = self.hovered
                && self.fired
            {
                actions.push(Action::Cancel { id: prev, from: Tier::T1Warm });
            }
            self.hovered = cur;
            self.enter_s = frame.now_s;
            self.fired = false;
        }
        let mut posteriors = Vec::with_capacity(targets.len());
        let mut p_null = 1.0;
        if let Some(id) = self.hovered {
            let dwell = frame.now_s - self.enter_s;
            let p = if dwell >= 0.120 { 0.85 } else { (dwell / 0.120) * 0.45 };
            p_null = 1.0 - p;
            if dwell >= 0.120 && !self.fired && !frame.is_resizing {
                self.fired = true;
                actions.push(Action::Trigger { id, tier: Tier::T1Warm, prob: p, eta_s: 0.0 });
            }
            for t in targets {
                let prob = if t.id == id { p } else { 0.0 };
                let active_tier = if t.id == id && self.fired { Tier::T1Warm } else { Tier::None };
                posteriors.push(TargetPosterior { id: t.id, prob, eta_s: 0.0, active_tier });
            }
        } else {
            for t in targets {
                posteriors.push(TargetPosterior { id: t.id, prob: 0.0, eta_s: 1.0, active_tier: Tier::None });
            }
        }
        PredictStep { p_null, posteriors, actions }
    }

    fn on_scroll(&mut self, _scroll: ScrollInput) {}

    fn on_mouse_down(&mut self, _pos: Vec2, _now_s: f64, _targets: &[Target]) -> Option<Action> {
        // Current Polarity has no MouseDown boost; opens on click.
        None
    }

    fn on_mouse_exit(&mut self, _now_s: f64) -> Vec<Action> {
        let mut out = Vec::new();
        if let Some(prev) = self.hovered.take()
            && self.fired
        {
            out.push(Action::Cancel { id: prev, from: Tier::T1Warm });
        }
        self.fired = false;
        out
    }

    fn on_click_outcome(&mut self, _clicked_id: TargetId, _now_s: f64, _saved_ms: u32) {}
    fn on_preheat_expired(&mut self, _expired_id: TargetId, _now_s: f64) {}
}

// ============================================================================
// Baseline 1: Naive Linear Velocity Ray / Cone Projection (Foresight-like)
// ============================================================================

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct Baseline1VelocityCone {
    history: Vec<(f64, Vec2)>,
    fired: Vec<TargetId>,
}

#[allow(dead_code)]
impl Baseline1VelocityCone {
    fn estimate_vel(&self, now_s: f64) -> Vec2 {
        let cutoff = now_s - 0.065;
        let first = self.history.iter().find(|&&(t, _)| t >= cutoff);
        let last = self.history.last();
        if let (Some(&(t0, p0)), Some(&(t1, p1))) = (first, last)
            && t1 - t0 > 0.005
        {
            return (p1 - p0).scale(1.0 / (t1 - t0));
        }
        Vec2::ZERO
    }
}

impl Predictor for Baseline1VelocityCone {
    fn reset_session(&mut self) {
        self.history.clear();
        self.fired.clear();
    }

    fn on_move(&mut self, pos: Vec2, frame: &InputFrame, targets: &[Target]) -> PredictStep {
        if let Some(&(lt, _)) = self.history.last()
            && frame.now_s - lt > 0.25
        {
            self.history.clear();
            self.fired.clear();
        }
        self.history.push((frame.now_s, pos));
        if self.history.len() > 96 {
            self.history.drain(0..32);
        }

        let vel = self.estimate_vel(frame.now_s);
        let speed = vel.norm();
        let mut scores = vec![0.0f64; targets.len()];
        let mut actions = Vec::new();

        if speed > 140.0 {
            let dir = vel.scale(1.0 / speed);
            let reach = (speed * 0.16).clamp(40.0, 420.0);
            let mut best: Option<(usize, f64)> = None;

            for (i, t) in targets.iter().enumerate() {
                if let Some((d_ent, _)) = t.bounds.ray_entry_exit(pos, dir)
                    && d_ent <= reach
                {
                    let s = 1.0 / (1.0 + d_ent / 160.0);
                    scores[i] = s;
                    if best.is_none_or(|(_, bd)| d_ent < bd) {
                        best = Some((i, d_ent));
                    }
                } else {
                    let to = t.bounds.center() - pos;
                    let d = to.norm();
                    if d > 1.0 && d <= reach {
                        let cos_a = to.dot(dir) / d;
                        if cos_a > 0.95 {
                            scores[i] = 0.5 * cos_a / (1.0 + d / 200.0);
                        }
                    }
                }
            }

            if let Some((idx, d_ent)) = best {
                let id = targets[idx].id;
                if !self.fired.contains(&id) {
                    self.fired.push(id);
                    let tier = if d_ent < 90.0 { Tier::T2Commit } else { Tier::T1Warm };
                    actions.push(Action::Trigger { id, tier, prob: 0.72, eta_s: d_ent / speed.max(1.0) });
                }
            }
        }

        let sum_s: f64 = scores.iter().sum();
        let p_null = if sum_s > 0.0 { 1.0 / (1.0 + 2.5 * sum_s) } else { 0.95 };
        let scale = if sum_s > 0.0 { (1.0 - p_null) / sum_s } else { 0.0 };
        let posteriors = targets
            .iter()
            .enumerate()
            .map(|(i, t)| TargetPosterior {
                id: t.id,
                prob: scores[i] * scale,
                eta_s: 0.16,
                active_tier: if self.fired.contains(&t.id) { Tier::T1Warm } else { Tier::None },
            })
            .collect();

        PredictStep { p_null, posteriors, actions }
    }

    fn on_scroll(&mut self, _scroll: ScrollInput) {}

    fn on_mouse_down(&mut self, _pos: Vec2, _now_s: f64, _targets: &[Target]) -> Option<Action> {
        None
    }

    fn on_mouse_exit(&mut self, _now_s: f64) -> Vec<Action> {
        self.fired.clear();
        Vec::new()
    }

    fn on_click_outcome(&mut self, _clicked_id: TargetId, _now_s: f64, _saved_ms: u32) {
        self.fired.clear();
    }

    fn on_preheat_expired(&mut self, expired_id: TargetId, _now_s: f64) {
        self.fired.retain(|&id| id != expired_id);
    }
}

// ============================================================================
// Baseline 2: Strong Fitts-Weighted Velocity + Dwell + Basic Scroll Gate
// ============================================================================

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Baseline2FittsDwell {
    last_pos: Option<Vec2>,
    last_t: f64,
    ema_vel: Vec2,
    ema_speed: f64,
    prev_speed: f64,
    last_scroll_s: f64,
    hovered: Option<TargetId>,
    hover_since_s: f64,
    fired_t1: Vec<TargetId>,
    fired_t2: Vec<TargetId>,
}

impl Default for Baseline2FittsDwell {
    fn default() -> Self {
        Self {
            last_pos: None,
            last_t: 0.0,
            ema_vel: Vec2::ZERO,
            ema_speed: 0.0,
            prev_speed: 0.0,
            last_scroll_s: f64::NEG_INFINITY,
            hovered: None,
            hover_since_s: 0.0,
            fired_t1: Vec::new(),
            fired_t2: Vec::new(),
        }
    }
}

impl Predictor for Baseline2FittsDwell {
    fn reset_session(&mut self) {
        *self = Self::default();
    }

    fn on_move(&mut self, pos: Vec2, frame: &InputFrame, targets: &[Target]) -> PredictStep {
        let dt = (frame.now_s - self.last_t).max(0.0);
        if let Some(lp) = self.last_pos {
            if dt > 0.20 {
                self.ema_vel = Vec2::ZERO;
                self.ema_speed = 0.0;
                self.prev_speed = 0.0;
                self.fired_t1.clear();
                self.fired_t2.clear();
            } else if dt > 0.0005 {
                let raw_v = (pos - lp).scale(1.0 / dt);
                let alpha = 1.0 - (-dt / 0.030).exp();
                self.prev_speed = self.ema_speed;
                self.ema_vel = self.ema_vel.scale(1.0 - alpha) + raw_v.scale(alpha);
                self.ema_speed = self.ema_vel.norm();
            }
        }
        self.last_pos = Some(pos);
        self.last_t = frame.now_s;

        // Basic scroll gate (200ms).
        let scroll_blocked = frame.now_s - self.last_scroll_s < 0.22 || frame.scroll_velocity_px_s.abs() > 30.0;
        let cur_hover = targets.iter().find(|t| t.bounds.contains(pos)).map(|t| t.id);
        if cur_hover != self.hovered {
            self.hovered = cur_hover;
            self.hover_since_s = frame.now_s;
        }
        let dwell = if self.hovered.is_some() { frame.now_s - self.hover_since_s } else { 0.0 };
        let decel = self.ema_speed < self.prev_speed - 5.0;

        let mut logits = Vec::with_capacity(targets.len() + 1);
        let speed = self.ema_speed;
        let dir = if speed > 10.0 { self.ema_vel.scale(1.0 / speed) } else { Vec2::ZERO };

        // Null logit: high when still, scrolling, or heading toward top bar.
        let null_logit = if scroll_blocked || pos.y < 68.0 {
            6.0
        } else if speed < 30.0 && dwell < 0.06 {
            2.4
        } else {
            0.7
        };
        logits.push(null_logit);

        for t in targets {
            let to = t.bounds.center() - pos;
            let d = to.norm();
            let inside = t.bounds.contains(pos);
            let id_bits = (d / t.bounds.min_dim() + 1.0).log2();
            let mut z = -1.6 * id_bits;
            if speed > 80.0 && d > 1.0 {
                let cos_a = (to.dot(dir) / d).clamp(-1.0, 1.0);
                if cos_a > 0.0 {
                    z += 3.8 * cos_a.powi(3);
                } else {
                    z -= 2.5;
                }
            }
            if decel && speed > 60.0 && speed < 700.0 && d < 260.0 {
                z += 0.9;
            }
            if inside && speed < 220.0 && dwell >= 0.055 {
                z += 2.2 + (dwell * 6.0).min(2.0);
            }
            logits.push(z);
        }

        let max_l = logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let exps: Vec<f64> = logits.iter().map(|&z| (z - max_l).exp()).collect();
        let sum: f64 = exps.iter().sum();
        let p_null = exps[0] / sum;
        let mut posteriors = Vec::with_capacity(targets.len());
        let mut best_i = None;
        let mut best_p = 0.0;
        for (i, t) in targets.iter().enumerate() {
            let p = exps[i + 1] / sum;
            if p > best_p {
                best_p = p;
                best_i = Some(i);
            }
            let tier = if self.fired_t2.contains(&t.id) {
                Tier::T2Commit
            } else if self.fired_t1.contains(&t.id) {
                Tier::T1Warm
            } else {
                Tier::None
            };
            posteriors.push(TargetPosterior { id: t.id, prob: p, eta_s: 0.18, active_tier: tier });
        }

        let mut actions = Vec::new();
        if !scroll_blocked
            && !frame.is_resizing
            && let Some(i) = best_i
        {
            let id = targets[i].id;
            if best_p >= 0.68 && !self.fired_t2.contains(&id) {
                self.fired_t2.push(id);
                if !self.fired_t1.contains(&id) {
                    self.fired_t1.push(id);
                }
                actions.push(Action::Trigger { id, tier: Tier::T2Commit, prob: best_p, eta_s: 0.12 });
            } else if best_p >= 0.36 && p_null < 0.48 && !self.fired_t1.contains(&id) && self.fired_t1.len() < 2 {
                self.fired_t1.push(id);
                actions.push(Action::Trigger { id, tier: Tier::T1Warm, prob: best_p, eta_s: 0.18 });
            }
        }

        PredictStep { p_null, posteriors, actions }
    }

    fn on_scroll(&mut self, scroll: ScrollInput) {
        self.last_scroll_s = scroll.now_s;
    }

    fn on_mouse_down(&mut self, pos: Vec2, _now_s: f64, targets: &[Target]) -> Option<Action> {
        for t in targets {
            if t.bounds.contains(pos) && !self.fired_t2.contains(&t.id) {
                self.fired_t2.push(t.id);
                return Some(Action::Trigger { id: t.id, tier: Tier::T2Commit, prob: 1.0, eta_s: 0.0 });
            }
        }
        None
    }

    fn on_mouse_exit(&mut self, _now_s: f64) -> Vec<Action> {
        self.fired_t1.clear();
        self.fired_t2.clear();
        Vec::new()
    }

    fn on_click_outcome(&mut self, _clicked_id: TargetId, _now_s: f64, _saved_ms: u32) {
        self.fired_t1.clear();
        self.fired_t2.clear();
    }

    fn on_preheat_expired(&mut self, expired_id: TargetId, _now_s: f64) {
        self.fired_t1.retain(|&id| id != expired_id);
        self.fired_t2.retain(|&id| id != expired_id);
    }
}
