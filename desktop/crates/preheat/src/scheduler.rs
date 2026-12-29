//! Slot 5 — OSLA + Multihypothesis SPRT tiered preheat scheduler with Schmitt hysteresis,
//! confirm-to-cancel dwell, post-cancel cooldown, `Action::Touch` keepalive, `MouseDown`
//! instant boost, and frame-jank / rate-limit / Srinath circuit breakers (#29, #31, #34, #36, #45).

use crate::adapt::OnlineCalibrator;
use crate::bridge::BridgeTargetEval;
use crate::config::{
    Action, InputFrame, PreheatConfig, Regime, StepOutput, SuppressReason, Target, TargetId, TargetPosterior, Tier,
};

const ACTIVE_CAP: usize = 12;
const COOLDOWN_CAP: usize = 16;

#[derive(Clone, Copy, Debug, Default)]
struct ActiveSlot {
    id: TargetId,
    tier: Tier,
    triggered_at_s: f64,
    last_touched_s: f64,
    below_cancel_since_s: Option<f64>,
    active: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct CooldownSlot {
    id: TargetId,
    until_s: f64,
    active: bool,
}

/// Candidate summary handed from Slot 3 to Slot 5 for zero-alloc scheduling.
#[derive(Clone, Copy, Debug, Default)]
pub struct CandidateInput {
    pub id: TargetId,
    pub prob: f64,
    pub eta_s: f64,
    pub cdf_t1: f64,
    pub cdf_t2: f64,
    pub is_anilist_only: bool,
    pub is_cached_t1: bool,
    pub is_cached_t2: bool,
    pub is_scroll_tainted: bool,
}

impl CandidateInput {
    #[inline]
    pub fn from_eval(
        t: &Target,
        prob: f64,
        ev: &BridgeTargetEval,
        is_scroll_tainted: bool,
        cfg: &PreheatConfig,
    ) -> Self {
        Self {
            id: t.id,
            prob,
            eta_s: ev.eta_s,
            cdf_t1: ev.cdf(cfg.latency_t1_s + 0.08),
            cdf_t2: ev.cdf(cfg.latency_t2_s),
            is_anilist_only: t.is_anilist_only,
            is_cached_t1: t.is_cached_t1,
            is_cached_t2: t.is_cached_t2,
            is_scroll_tainted,
        }
    }
}

/// Stack-allocated OSLA + MSPRT tiered scheduler.
#[derive(Clone, Debug)]
pub struct PreheatScheduler {
    slots: [ActiveSlot; ACTIVE_CAP],
    cooldowns: [CooldownSlot; COOLDOWN_CAP],
    jank_pause_until_s: f64,
    rate_limit_until_s: f64,
    rate_limit_backoff_s: f64,
}

impl Default for PreheatScheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl PreheatScheduler {
    pub fn new() -> Self {
        Self {
            slots: [ActiveSlot::default(); ACTIVE_CAP],
            cooldowns: [CooldownSlot::default(); COOLDOWN_CAP],
            jank_pause_until_s: f64::NEG_INFINITY,
            rate_limit_until_s: f64::NEG_INFINITY,
            rate_limit_backoff_s: 30.0,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Return the currently active preheat tier for `id` (`Tier::None` if inactive).
    #[inline]
    pub fn active_tier(&self, id: TargetId) -> Tier {
        for s in &self.slots {
            if s.active && s.id == id {
                return s.tier;
            }
        }
        Tier::None
    }

    /// Remove an expired or clicked slot and return the tier it held.
    pub fn clear_slot(&mut self, id: TargetId) -> Tier {
        for s in &mut self.slots {
            if s.active && s.id == id {
                let tier = s.tier;
                s.active = false;
                return tier;
            }
        }
        Tier::None
    }

    /// Cancel all active speculative slots (e.g. on window exit or occlusion) and emit `Action::Cancel`.
    pub fn cancel_all(&mut self, now_s: f64, out: &mut StepOutput, cooldown_s: f64) {
        for i in 0..ACTIVE_CAP {
            if self.slots[i].active {
                let id = self.slots[i].id;
                let tier = self.slots[i].tier;
                self.slots[i].active = false;
                if tier >= Tier::T1Warm {
                    self.set_cooldown(id, now_s + cooldown_s);
                    out.push_action(Action::Cancel { id, from: tier });
                }
            }
        }
    }

    /// Immediate Tier-2 commit on `MouseDown` (Shopify pattern: 80–200ms free lead, ~0% waste).
    /// Bypasses trajectory/shake gates while strictly respecting AniList/cache checks.
    pub fn on_mouse_down(&mut self, target: &Target, now_s: f64) -> Option<Action> {
        if target.is_cached_t2 {
            return None;
        }
        let current = self.active_tier(target.id);
        if current == Tier::T2Commit {
            self.upsert_slot(target.id, Tier::T2Commit, now_s);
            return Some(Action::Touch { id: target.id, tier: Tier::T2Commit });
        }
        // Promote immediately to T2Commit (host `Store::preheat_t2` still skips AniList metadata).
        self.upsert_slot(target.id, Tier::T2Commit, now_s);
        Some(Action::Trigger { id: target.id, tier: Tier::T2Commit, prob: 1.0, eta_s: 0.0 })
    }

    /// Gamepad/keyboard focus move handler (#31 / #44 cadence gate).
    pub fn on_focus_move(&mut self, id: TargetId, now_s: f64, rapid_repeat: bool) -> Option<Action> {
        let desired = if rapid_repeat { Tier::T0Local } else { Tier::T1Warm };
        let cur = self.active_tier(id);
        if cur >= desired {
            self.upsert_slot(id, cur, now_s);
            return Some(Action::Touch { id, tier: cur });
        }
        self.upsert_slot(id, desired, now_s);
        Some(Action::Trigger { id, tier: desired, prob: if rapid_repeat { 0.35 } else { 0.75 }, eta_s: 0.14 })
    }

    /// Evaluate tiered preheat promotions, keepalive touches, and hysteresis cancellations.
    pub fn step(
        &mut self,
        candidates: &[CandidateInput],
        p_null: f64,
        regime: Regime,
        regime_suppress: Option<SuppressReason>,
        stroke_age_s: f64,
        frame: &InputFrame,
        cal: &OnlineCalibrator,
        cfg: &PreheatConfig,
        out: &mut StepOutput,
    ) {
        let now_s = frame.now_s;

        // Update circuit breakers (FrameJank & RateLimited).
        if frame.frame_jank || frame.visible_loading_count > 4 {
            self.jank_pause_until_s = self.jank_pause_until_s.max(now_s + 0.250);
        }
        if frame.is_rate_limited {
            if now_s >= self.rate_limit_until_s {
                self.rate_limit_until_s = now_s + self.rate_limit_backoff_s;
                self.rate_limit_backoff_s = (self.rate_limit_backoff_s * 2.0).min(120.0);
            }
        } else if now_s > self.rate_limit_until_s + 60.0 {
            self.rate_limit_backoff_s = 30.0;
        }

        // Determine effective suppression reason (hard suppression blocks new dispatches).
        let suppress = if let Some(r) = regime_suppress {
            Some(r)
        } else if now_s < self.jank_pause_until_s {
            Some(SuppressReason::FrameJank)
        } else if now_s < self.rate_limit_until_s {
            Some(SuppressReason::RateLimited)
        } else {
            None
        };
        out.suppressed = suppress;

        // Find top-1 and top-2 candidates + entropy & effective candidate count K_eff.
        let mut top1_idx: Option<usize> = None;
        let mut top2_idx: Option<usize> = None;
        let mut sum_p2 = 0.0;
        let mut entropy = 0.0;
        for (i, c) in candidates.iter().enumerate() {
            if c.prob > 1e-12 {
                sum_p2 += c.prob * c.prob;
                entropy -= c.prob * c.prob.ln();
            }
            if top1_idx.is_none_or(|b| c.prob > candidates[b].prob) {
                top2_idx = top1_idx;
                top1_idx = Some(i);
            } else if top2_idx.is_none_or(|b| c.prob > candidates[b].prob) {
                top2_idx = Some(i);
            }
        }
        if p_null > 1e-12 {
            entropy -= p_null * p_null.ln();
        }
        let max_h = ((candidates.len() + 1).max(2) as f64).ln();
        let h_norm = (entropy / max_h).clamp(0.0, 1.0);
        let k_eff = if sum_p2 > 1e-9 { (1.0 - p_null).powi(2) / sum_p2 } else { candidates.len() as f64 };

        if let Some(i1) = top1_idx {
            let c1 = candidates[i1];
            out.top1 = Some(TargetPosterior {
                id: c1.id,
                prob: c1.prob,
                eta_s: c1.eta_s,
                active_tier: self.active_tier(c1.id),
            });
        }
        if let Some(i2) = top2_idx {
            let c2 = candidates[i2];
            out.top2 = Some(TargetPosterior {
                id: c2.id,
                prob: c2.prob,
                eta_s: c2.eta_s,
                active_tier: self.active_tier(c2.id),
            });
        }

        let (t2_prob_on, cool_mult) = cal.srinath_t2_adjust(cfg.t2_prob_on, now_s);
        let eff_cooldown = cfg.cancel_cooldown_s * cool_mult;

        // 1. Evaluate hysteresis cancellation & keepalive `Touch` for already-active slots.
        for i in 0..ACTIVE_CAP {
            if !self.slots[i].active {
                continue;
            }
            let slot_id = self.slots[i].id;
            let slot_tier = self.slots[i].tier;
            let cand = candidates.iter().find(|c| c.id == slot_id);
            let prob = cand.map_or(0.0, |c| c.prob);

            let cancel_thresh = match slot_tier {
                Tier::None => 0.0,
                Tier::T0Local => (cfg.t0_prob_on - 0.08).max(0.02),
                Tier::T1Warm => (cfg.t1_prob_on - cfg.hysteresis_band).max(0.05),
                Tier::T2Commit => (t2_prob_on - cfg.hysteresis_band).max(0.15),
            };

            let force_cancel = matches!(
                suppress,
                Some(
                    SuppressReason::Resizing
                        | SuppressReason::Occluded
                        | SuppressReason::Unfocused
                        | SuppressReason::ScrollCooldown
                )
            );
            let below = force_cancel || cand.is_none() || prob < cancel_thresh;

            if below {
                let since = *self.slots[i].below_cancel_since_s.get_or_insert(now_s);
                let elapsed_below = now_s - since;
                let age = (now_s - self.slots[i].triggered_at_s).max(0.0);
                // Sunk-cost guard (#45, #60 fix #1): protect T1 ONLY while in-flight [0.5*L1, L1).
                // Once age >= L1 (download done), retire silently so the slot frees up and never deadlocks!
                let t1_in_sunk_window = slot_tier == Tier::T1Warm
                    && !force_cancel
                    && age > 0.5 * cfg.latency_t1_s
                    && age < cfg.latency_t1_s;
                let retire_done_t1 = slot_tier == Tier::T1Warm && !force_cancel && age >= cfg.latency_t1_s;
                let retire_stale_t2 = slot_tier == Tier::T2Commit && !force_cancel && age >= 2.0 * cfg.latency_t2_s;

                if (force_cancel || elapsed_below >= cfg.cancel_dwell_s) && !t1_in_sunk_window {
                    self.slots[i].active = false;
                    if slot_tier >= Tier::T1Warm {
                        self.set_cooldown(slot_id, now_s + eff_cooldown);
                        if !retire_done_t1 && !retire_stale_t2 {
                            out.push_action(Action::Cancel { id: slot_id, from: slot_tier });
                        }
                    }
                }
            } else {
                self.slots[i].below_cancel_since_s = None;
                // Emit `Action::Touch` every >= 120 ms while hot so `Store::tidy` (400 ms) keeps it alive!
                if slot_tier >= Tier::T1Warm && now_s - self.slots[i].last_touched_s >= 0.120 {
                    self.slots[i].last_touched_s = now_s;
                    out.push_action(Action::Touch { id: slot_id, tier: slot_tier });
                }
            }
        }

        // If suppressed, emit ZERO new triggers.
        if suppress.is_some() {
            return;
        }

        // Count active slots per tier.
        let mut active_t0 = 0usize;
        let mut active_t1 = 0usize;
        let mut active_t2 = 0usize;
        for s in &self.slots {
            if s.active {
                match s.tier {
                    Tier::None => {}
                    Tier::T0Local => active_t0 += 1,
                    Tier::T1Warm => active_t1 += 1,
                    Tier::T2Commit => active_t2 += 1,
                }
            }
        }

        // Launch-spike guard (#60 fix #2): wait >= 48 ms after stroke onset (unless TerminalHoming)
        // before dispatching new T1/T2 triggers so cycle-1 violent shake flips & launch FPs are blocked.
        let launch_settled = stroke_age_s >= 0.048 || regime == Regime::TerminalHoming;

        // 2. Tier-2 Single-Winner Commit (MSPRT delta_b + OSLA + RAM/Decoder headroom guard).
        if launch_settled && let Some(i1) = top1_idx {
            let c1 = candidates[i1];
            let p2 = top2_idx.map_or(1e-6, |i2| candidates[i2].prob.max(1e-6));
            let log_margin = (c1.prob.max(1e-6) / p2).ln();
            let homing_override = regime == Regime::TerminalHoming && !c1.is_scroll_tainted;
            let osla_ok = c1.cdf_t2 >= 0.35 || homing_override;
            let msprt_t2_ok = c1.prob >= t2_prob_on
                && p_null < cfg.t2_p_null_max
                && log_margin >= cfg.t2_log_margin_min
                && h_norm <= cfg.t2_h_norm_max
                && osla_ok
                && !c1.is_scroll_tainted;

            if msprt_t2_ok && !c1.is_cached_t2 && self.active_tier(c1.id) < Tier::T2Commit {
                let cooldown_ok = !self.in_cooldown(c1.id, now_s) || c1.prob >= 0.90;
                if frame.spec_ram_ratio >= 1.0 {
                    out.suppressed = Some(SuppressReason::RamBudget);
                } else if frame.decoder_headroom <= 1 {
                    out.suppressed = Some(SuppressReason::DecoderBusy);
                } else if cooldown_ok && frame.visible_loading_count <= 2 && active_t2 < cfg.max_t2_slots {
                    self.upsert_slot(c1.id, Tier::T2Commit, now_s);
                    active_t2 += 1;
                    out.push_action(Action::Trigger {
                        id: c1.id,
                        tier: Tier::T2Commit,
                        prob: c1.prob,
                        eta_s: c1.eta_s,
                    });
                }
            }
        }

        // 3. Tier-1 Warm (Single-Winner OR Top-2 Hedge via MSPRT delta_a + OSLA).
        if launch_settled && p_null < cfg.t1_p_null_max && frame.visible_loading_count <= 2 {
            let mut t1_targets = [None; 2];
            if let Some(i1) = top1_idx {
                let c1 = candidates[i1];
                if !c1.is_scroll_tainted && c1.prob >= cfg.t1_prob_on && c1.cdf_t1 >= 0.25 {
                    t1_targets[0] = Some(c1);
                }
                if cfg.flags.use_top2_hedge
                    && let Some(i2) = top2_idx
                {
                    let c2 = candidates[i2];
                    let hedge_ok = (c1.prob + c2.prob) >= cfg.t1_top2_sum_min
                        && c2.prob >= cfg.t1_top2_second_min
                        && k_eff <= cfg.t1_keff_max
                        && !c2.is_scroll_tainted
                        && c2.cdf_t1 >= 0.25;
                    if hedge_ok {
                        if t1_targets[0].is_none() && !c1.is_scroll_tainted {
                            t1_targets[0] = Some(c1);
                        }
                        t1_targets[1] = Some(c2);
                    }
                }
            }

            for c in t1_targets.into_iter().flatten() {
                if active_t1 + active_t2 >= cfg.max_t1_slots {
                    break;
                }
                if !c.is_cached_t1 && self.active_tier(c.id) < Tier::T1Warm {
                    let cooldown_ok = !self.in_cooldown(c.id, now_s) || c.prob >= 0.90;
                    if cooldown_ok {
                        self.upsert_slot(c.id, Tier::T1Warm, now_s);
                        active_t1 += 1;
                        out.push_action(Action::Trigger { id: c.id, tier: Tier::T1Warm, prob: c.prob, eta_s: c.eta_s });
                    }
                }
            }
        }

        // 4. Tier-0 Local (zero API quota, zero network; up to `max_t0_slots`).
        if p_null < cfg.t0_p_null_max {
            for c in candidates {
                if active_t0 >= cfg.max_t0_slots {
                    break;
                }
                if c.prob >= cfg.t0_prob_on && !c.is_scroll_tainted && self.active_tier(c.id) == Tier::None {
                    self.upsert_slot(c.id, Tier::T0Local, now_s);
                    active_t0 += 1;
                    out.push_action(Action::Trigger { id: c.id, tier: Tier::T0Local, prob: c.prob, eta_s: c.eta_s });
                }
            }
        }

        // Refresh top1/top2 active_tier after scheduling mutations.
        if let Some(t1) = &mut out.top1 {
            t1.active_tier = self.active_tier(t1.id);
        }
        if let Some(t2) = &mut out.top2 {
            t2.active_tier = self.active_tier(t2.id);
        }
    }

    fn upsert_slot(&mut self, id: TargetId, tier: Tier, now_s: f64) {
        let mut oldest_idx = 0usize;
        let mut oldest_t = f64::INFINITY;
        for (i, s) in self.slots.iter_mut().enumerate() {
            if s.active && s.id == id {
                if tier > s.tier {
                    s.tier = tier;
                    s.triggered_at_s = now_s;
                }
                s.last_touched_s = now_s;
                s.below_cancel_since_s = None;
                return;
            }
            if !s.active {
                *s = ActiveSlot {
                    id,
                    tier,
                    triggered_at_s: now_s,
                    last_touched_s: now_s,
                    below_cancel_since_s: None,
                    active: true,
                };
                return;
            }
            if s.last_touched_s < oldest_t {
                oldest_t = s.last_touched_s;
                oldest_idx = i;
            }
        }
        self.slots[oldest_idx] = ActiveSlot {
            id,
            tier,
            triggered_at_s: now_s,
            last_touched_s: now_s,
            below_cancel_since_s: None,
            active: true,
        };
    }

    fn set_cooldown(&mut self, id: TargetId, until_s: f64) {
        let mut oldest_idx = 0usize;
        let mut oldest_t = f64::INFINITY;
        for (i, c) in self.cooldowns.iter_mut().enumerate() {
            if c.active && c.id == id {
                c.until_s = c.until_s.max(until_s);
                return;
            }
            if !c.active {
                *c = CooldownSlot { id, until_s, active: true };
                return;
            }
            if c.until_s < oldest_t {
                oldest_t = c.until_s;
                oldest_idx = i;
            }
        }
        self.cooldowns[oldest_idx] = CooldownSlot { id, until_s, active: true };
    }

    fn in_cooldown(&self, id: TargetId, now_s: f64) -> bool {
        for c in &self.cooldowns {
            if c.active && c.id == id && now_s < c.until_s {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hysteresis_prevents_cancel_chatter_and_enforces_cooldown() {
        let cfg = PreheatConfig::default();
        let cal = OnlineCalibrator::new(&cfg);
        let mut sched = PreheatScheduler::new();
        let frame = InputFrame { now_s: 1.0, decoder_headroom: 4, ..Default::default() };

        // High confidence -> triggers T2Commit.
        let c_hi = [
            CandidateInput { id: 1, prob: 0.85, eta_s: 0.15, cdf_t1: 0.9, cdf_t2: 0.9, ..Default::default() },
            CandidateInput { id: 2, prob: 0.05, eta_s: 0.30, cdf_t1: 0.4, cdf_t2: 0.4, ..Default::default() },
        ];
        let mut out = StepOutput::default();
        sched.step(&c_hi, 0.10, Regime::TerminalHoming, None, 0.10, &frame, &cal, &cfg, &mut out);
        assert_eq!(sched.active_tier(1), Tier::T2Commit);

        // Slight drop to 0.66 (still above theta_cancel = 0.62) -> stays T2Commit, zero cancel!
        let c_mid = [
            CandidateInput { id: 1, prob: 0.66, eta_s: 0.15, cdf_t1: 0.9, cdf_t2: 0.9, ..Default::default() },
            CandidateInput { id: 2, prob: 0.15, eta_s: 0.30, cdf_t1: 0.4, cdf_t2: 0.4, ..Default::default() },
        ];
        let mut out2 = StepOutput::default();
        sched.step(
            &c_mid,
            0.25,
            Regime::BallisticApproach,
            None,
            0.12,
            &InputFrame { now_s: 1.02, ..frame },
            &cal,
            &cfg,
            &mut out2,
        );
        assert_eq!(sched.active_tier(1), Tier::T2Commit);

        // Collapse to 0.10 for > 32 ms -> cancels cleanly!
        let c_lo = [CandidateInput { id: 1, prob: 0.10, eta_s: 0.3, cdf_t1: 0.2, cdf_t2: 0.2, ..Default::default() }];
        let mut out3 = StepOutput::default();
        sched.step(
            &c_lo,
            0.90,
            Regime::ExploratoryScan,
            None,
            0.13,
            &InputFrame { now_s: 1.03, ..frame },
            &cal,
            &cfg,
            &mut out3,
        );
        assert_eq!(sched.active_tier(1), Tier::T2Commit, "needs 32 ms confirm dwell");

        let mut out4 = StepOutput::default();
        sched.step(
            &c_lo,
            0.90,
            Regime::ExploratoryScan,
            None,
            0.18,
            &InputFrame { now_s: 1.08, ..frame },
            &cal,
            &cfg,
            &mut out4,
        );
        assert_eq!(sched.active_tier(1), Tier::None);
        assert!(out4.iter_actions().any(|a| matches!(a, Action::Cancel { id: 1, from: Tier::T2Commit })));
    }

    #[test]
    fn completed_t1_slots_retire_without_deadlocking_goal() {
        let mut cfg = PreheatConfig::default();
        cfg.flags.use_top2_hedge = true;
        let cal = OnlineCalibrator::new(&cfg);
        let mut sched = PreheatScheduler::new();
        let frame = InputFrame { now_s: 1.0, decoder_headroom: 4, ..Default::default() };
        let early = [
            CandidateInput { id: 1, prob: 0.40, eta_s: 0.18, cdf_t1: 0.85, cdf_t2: 0.8, ..Default::default() },
            CandidateInput { id: 2, prob: 0.32, eta_s: 0.20, cdf_t1: 0.80, cdf_t2: 0.8, ..Default::default() },
        ];
        let mut out = StepOutput::default();
        sched.step(&early, 0.28, Regime::BallisticApproach, None, 0.08, &frame, &cal, &cfg, &mut out);
        assert_eq!(sched.active_tier(1), Tier::T1Warm);
        assert_eq!(sched.active_tier(2), Tier::T1Warm);

        // After latency_t1_s (0.16s), cards 1 & 2 collapse while goal card 3 rises -> slots retire cleanly & card 3 triggers!
        let late = [
            CandidateInput { id: 1, prob: 0.02, eta_s: 0.30, cdf_t1: 0.2, cdf_t2: 0.2, ..Default::default() },
            CandidateInput { id: 2, prob: 0.02, eta_s: 0.30, cdf_t1: 0.2, cdf_t2: 0.2, ..Default::default() },
            CandidateInput { id: 3, prob: 0.86, eta_s: 0.12, cdf_t1: 0.9, cdf_t2: 0.9, ..Default::default() },
        ];
        let mut out_mid = StepOutput::default();
        sched.step(
            &late,
            0.10,
            Regime::TerminalHoming,
            None,
            0.26,
            &InputFrame { now_s: 1.18, ..frame },
            &cal,
            &cfg,
            &mut out_mid,
        );
        let mut out_done = StepOutput::default();
        sched.step(
            &late,
            0.10,
            Regime::TerminalHoming,
            None,
            0.31,
            &InputFrame { now_s: 1.23, ..frame },
            &cal,
            &cfg,
            &mut out_done,
        );
        assert_eq!(sched.active_tier(1), Tier::None);
        assert_eq!(sched.active_tier(2), Tier::None);
        assert!(sched.active_tier(3) >= Tier::T1Warm, "goal card 3 must not be deadlocked by completed T1 slots");
    }

    #[test]
    fn top2_hedge_triggers_two_t1_cards_when_split() {
        let mut cfg = PreheatConfig::default();
        cfg.flags.use_top2_hedge = true;
        let cal = OnlineCalibrator::new(&cfg);
        let mut sched = PreheatScheduler::new();
        let frame = InputFrame { now_s: 2.0, decoder_headroom: 4, ..Default::default() };
        let cands = [
            CandidateInput { id: 10, prob: 0.40, eta_s: 0.18, cdf_t1: 0.85, cdf_t2: 0.8, ..Default::default() },
            CandidateInput { id: 11, prob: 0.32, eta_s: 0.20, cdf_t1: 0.80, cdf_t2: 0.8, ..Default::default() },
        ];
        let mut out = StepOutput::default();
        sched.step(&cands, 0.28, Regime::BallisticApproach, None, 0.08, &frame, &cal, &cfg, &mut out);
        assert_eq!(sched.active_tier(10), Tier::T1Warm);
        assert_eq!(sched.active_tier(11), Tier::T1Warm);
    }
}
