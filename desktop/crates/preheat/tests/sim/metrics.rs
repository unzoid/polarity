//! Rigorous offline evaluation metrics, calibration (Brier & 15-bin equal-mass ECE),
//! MELS, WPC/WPR, Pass-Through FPR, per-class Negative FPR, and bootstrap 95% CIs (#24, #51).

use super::baselines::Predictor;
use super::generator::{Episode, EpisodeKind, SimEvent};
use polarity_preheat::{Action, InputFrame, TargetId, TargetPosterior, Tier};
use std::collections::{HashMap, HashSet};

pub const LEAD_BUCKETS_MS: [f64; 5] = [300.0, 200.0, 150.0, 100.0, 50.0];
const KB_T1: f64 = 45.0; // Header art warm / disk cache
const KB_T2: f64 = 220.0; // Detail metadata + decoded header texture

/// Comprehensive summary metrics for a single model across an evaluation corpus.
#[derive(Clone, Debug, Default)]
pub struct EvalReport {
    pub label: String,
    pub n_positives: usize,
    pub n_negatives: usize,
    /// % of positive clicks preloaded (`>= T1Warm`) strictly before `mousedown`.
    pub hit_rate_pre_md: f64,
    /// % of positive clicks reaching `T2Commit` strictly before `mousedown`.
    pub t2_hit_rate_pre_md: f64,
    /// % of positive clicks preloaded (`>= T1Warm`) before `click` (including MouseDown boost).
    pub hit_rate_pre_click: f64,
    /// Top-1 accuracy (and pre-triggered recall) at `[300, 200, 150, 100, 50]` ms before `mousedown`.
    pub top1_at_lead: [f64; 5],
    pub trig_at_lead: [f64; 5],
    /// Mean / p50 / p90 Effective Latency Saved (ms) at `L = 250 ms` (using `>= T1Warm` pre-click).
    pub mels_250_ms: f64,
    pub mels_250_p50: f64,
    pub mels_250_p90: f64,
    /// Mean Effective Latency Saved (ms) at `L = 250 ms` strictly before `mousedown` (pure trajectory value!).
    pub mels_pre_md_250_ms: f64,
    /// Per-positive-episode ELS values (for paired bootstrap CIs!).
    pub els_per_pos: Vec<f64>,
    /// Wasted Prefetches per True Click (`>= T1Warm` and `T2Commit`).
    pub wpc_t1: f64,
    pub wpc_t2: f64,
    /// Wasted Prefetch Ratio (`wasted / total_triggers`) for `>= T1Warm`.
    pub wpr_t1: f64,
    /// Wasted KB per Second of Latency Saved (`(wasted_t1*45 + wasted_t2*220) / total_saved_s`).
    pub wasted_kb_per_saved_s: f64,
    /// % of intermediate traversed cards falsely triggered (`>= T1Warm`) during positive reaches.
    pub passthrough_fpr: f64,
    pub passthrough_t2_fpr: f64,
    /// Pure-negative FPR (`>= T1Warm`) broken down by all 6 negative classes.
    pub neg_fpr_by_class: [f64; 6],
    pub neg_triggers_by_class: [usize; 6],
    pub neg_counts_by_class: [usize; 6],
    /// Multi-class Brier Score (including `k = 0` Null!).
    pub brier_score: f64,
    /// 15-bin equal-mass Expected Calibration Error on non-null / top-1 confidence.
    pub ece: f64,
}

fn neg_class_index(kind: EpisodeKind) -> Option<usize> {
    match kind {
        EpisodeKind::ReadingScan => Some(0),
        EpisodeKind::ChromeExit => Some(1),
        EpisodeKind::ScrollUnderCursor => Some(2),
        EpisodeKind::ParkedTremor => Some(3),
        EpisodeKind::ViolentShake => Some(4),
        EpisodeKind::HoverNoClick => Some(5),
        _ => None,
    }
}

/// Evaluate `predictor` across all sequential user sessions in `sessions`.
pub fn evaluate_predictor<P: Predictor>(label: &str, predictor: &mut P, sessions: &[Vec<Episode>]) -> EvalReport {
    let mut rep = EvalReport { label: label.to_owned(), ..Default::default() };

    let mut hits_pre_md = 0usize;
    let mut t2_hits_pre_md = 0usize;
    let mut hits_pre_click = 0usize;
    let mut top1_hits = [0usize; 5];
    let mut trig_hits = [0usize; 5];
    let mut lead_counts = [0usize; 5];

    let mut els_all: Vec<f64> = Vec::new();
    let mut els_pre_md_sum = 0.0;

    let mut total_t1_triggers = 0usize;
    let mut wasted_t1_triggers = 0usize;
    let mut wasted_t2_triggers = 0usize;

    let mut traversed_total = 0usize;
    let mut traversed_fp_t1 = 0usize;
    let mut traversed_fp_t2 = 0usize;

    let mut brier_sum = 0.0;
    let mut brier_n = 0usize;
    // Pairs of `(predicted_prob, actual_outcome_0_or_1)` for 15-bin equal-mass ECE.
    let mut cal_pairs: Vec<(f64, f64)> = Vec::new();

    for session in sessions {
        predictor.reset_session();

        for ep in session {
            let mut active_t1_time: HashMap<TargetId, f64> = HashMap::new();
            let mut active_t2_time: HashMap<TargetId, f64> = HashMap::new();
            let mut ever_t1: HashSet<TargetId> = HashSet::new();
            let mut ever_t2: HashSet<TargetId> = HashSet::new();
            let mut triggered_before_md_t1: HashMap<TargetId, f64> = HashMap::new();
            let mut triggered_before_md_t2: HashMap<TargetId, f64> = HashMap::new();

            // Capture snapshots at exact lead times `[300, 200, 150, 100, 50]` ms before `mousedown`.
            let mut lead_captured = [false; 5];
            let mut brier_captured = false;
            let neg_mid_idx = ep.events.len() / 2;

            let md_t = ep.mousedown_s;
            let click_t = ep.click_s;
            let mut last_step_t = 0.0;

            for (ev_idx, ev) in ep.events.iter().enumerate() {
                match ev {
                    SimEvent::Scroll(s) => {
                        predictor.on_scroll(*s);
                    }
                    SimEvent::Move { t_s, pos, scroll_vel_px_s, scroll_dy, newly_revealed } => {
                        last_step_t = *t_s;
                        let targets = if scroll_dy.abs() > 1e-6 || *newly_revealed {
                            ep.layout.shifted(*scroll_dy, *newly_revealed)
                        } else {
                            ep.layout.targets.clone()
                        };
                        let frame = InputFrame {
                            now_s: *t_s,
                            viewport_w: ep.layout.viewport_w,
                            viewport_h: ep.layout.viewport_h,
                            scroll_velocity_px_s: *scroll_vel_px_s,
                            ..Default::default()
                        };
                        let step = predictor.on_move(*pos, &frame, &targets);

                        for act in &step.actions {
                            match *act {
                                Action::Trigger { id, tier, .. } => {
                                    if tier >= Tier::T1Warm {
                                        ever_t1.insert(id);
                                        active_t1_time.entry(id).or_insert(*t_s);
                                        if md_t.is_some_and(|m| *t_s < m) {
                                            triggered_before_md_t1.entry(id).or_insert(*t_s);
                                        }
                                    }
                                    if tier == Tier::T2Commit {
                                        ever_t2.insert(id);
                                        active_t2_time.entry(id).or_insert(*t_s);
                                        if md_t.is_some_and(|m| *t_s < m) {
                                            triggered_before_md_t2.entry(id).or_insert(*t_s);
                                        }
                                    }
                                }
                                Action::Cancel { id, from } => {
                                    if from == Tier::T2Commit {
                                        active_t2_time.remove(&id);
                                    }
                                    if from >= Tier::T1Warm {
                                        active_t1_time.remove(&id);
                                    }
                                }
                                Action::Touch { .. } => {}
                            }
                        }

                        // Record lead-time accuracy snapshots on positive episodes.
                        if let (Some(goal_id), Some(m_t)) = (ep.clicked_target, md_t) {
                            let rem_ms = (m_t - *t_s) * 1000.0;
                            for (bi, &bucket) in LEAD_BUCKETS_MS.iter().enumerate() {
                                if !lead_captured[bi] && rem_ms <= bucket {
                                    lead_captured[bi] = true;
                                    lead_counts[bi] += 1;
                                    let top1 = step
                                        .posteriors
                                        .iter()
                                        .max_by(|a, b| a.prob.total_cmp(&b.prob))
                                        .map(|p| (p.id, p.prob));
                                    if let Some((tid, p)) = top1
                                        && tid == goal_id
                                        && p > step.p_null
                                    {
                                        top1_hits[bi] += 1;
                                    }
                                    if active_t1_time.contains_key(&goal_id) {
                                        trig_hits[bi] += 1;
                                    }
                                }
                            }
                            // Calibration snapshot at 120 ms before mousedown (decision window).
                            if !brier_captured && rem_ms <= 120.0 {
                                brier_captured = true;
                                record_calibration(
                                    step.p_null,
                                    &step.posteriors,
                                    Some(goal_id),
                                    &mut brier_sum,
                                    &mut brier_n,
                                    &mut cal_pairs,
                                );
                            }
                        } else if !brier_captured && ev_idx >= neg_mid_idx {
                            // Fair mid-episode decision-time snapshot on negatives (avoids extremum argmax bias).
                            brier_captured = true;
                            record_calibration(
                                step.p_null,
                                &step.posteriors,
                                None,
                                &mut brier_sum,
                                &mut brier_n,
                                &mut cal_pairs,
                            );
                        }
                    }
                    SimEvent::MouseDown { t_s, pos } => {
                        if let Some(Action::Trigger { id, tier, .. }) =
                            predictor.on_mouse_down(*pos, *t_s, &ep.layout.targets)
                        {
                            if tier >= Tier::T1Warm {
                                ever_t1.insert(id);
                                active_t1_time.entry(id).or_insert(*t_s);
                            }
                            if tier == Tier::T2Commit {
                                ever_t2.insert(id);
                                active_t2_time.entry(id).or_insert(*t_s);
                            }
                        }
                    }
                    SimEvent::Click { t_s, target_id } => {
                        let saved_ms = active_t1_time
                            .get(target_id)
                            .map_or(0, |&trig_t| ((*t_s - trig_t).max(0.0) * 1000.0).min(250.0) as u32);
                        predictor.on_click_outcome(*target_id, *t_s, saved_ms);
                    }
                    SimEvent::Exit { t_s } => {
                        let _ = predictor.on_mouse_exit(*t_s);
                    }
                }
            }

            // Deliver expiry negative feedback (`y = 0`) for any unclicked preheats (strictly online!).
            for &id in &ever_t1 {
                if ep.clicked_target != Some(id) {
                    predictor.on_preheat_expired(id, last_step_t + 0.35);
                }
            }

            // Account episode metrics.
            if let (Some(goal_id), Some(m_t), Some(c_t)) = (ep.clicked_target, md_t, click_t) {
                rep.n_positives += 1;
                if let Some(&t_trig) = triggered_before_md_t1.get(&goal_id)
                    && active_t1_time.contains_key(&goal_id)
                {
                    hits_pre_md += 1;
                    els_pre_md_sum += ((m_t - t_trig).max(0.0) * 1000.0).min(250.0);
                }
                if triggered_before_md_t2.contains_key(&goal_id) && active_t2_time.contains_key(&goal_id) {
                    t2_hits_pre_md += 1;
                }
                let els = if let Some(&t_trig) = active_t1_time.get(&goal_id) {
                    hits_pre_click += 1;
                    ((c_t - t_trig).max(0.0) * 1000.0).min(250.0)
                } else {
                    0.0
                };
                els_all.push(els);

                // Pass-through FPR across traversed intermediate cards.
                for &mid_id in &ep.traversed_intermediates {
                    traversed_total += 1;
                    if ever_t1.contains(&mid_id) {
                        traversed_fp_t1 += 1;
                    }
                    if ever_t2.contains(&mid_id) {
                        traversed_fp_t2 += 1;
                    }
                }
            } else {
                rep.n_negatives += 1;
                if let Some(ci) = neg_class_index(ep.kind) {
                    rep.neg_counts_by_class[ci] += 1;
                    if !ever_t1.is_empty() {
                        rep.neg_triggers_by_class[ci] += 1;
                    }
                }
                if !brier_captured {
                    record_calibration(1.0, &[], None, &mut brier_sum, &mut brier_n, &mut cal_pairs);
                }
            }

            // Waste accounting across all episodes.
            for &id in &ever_t1 {
                total_t1_triggers += 1;
                if ep.clicked_target != Some(id) {
                    wasted_t1_triggers += 1;
                }
            }
            for &id in &ever_t2 {
                if ep.clicked_target != Some(id) {
                    wasted_t2_triggers += 1;
                }
            }
        }
    }

    let pos_f = rep.n_positives.max(1) as f64;
    rep.hit_rate_pre_md = hits_pre_md as f64 / pos_f;
    rep.t2_hit_rate_pre_md = t2_hits_pre_md as f64 / pos_f;
    rep.hit_rate_pre_click = hits_pre_click as f64 / pos_f;
    for i in 0..5 {
        let denom = lead_counts[i].max(1) as f64;
        rep.top1_at_lead[i] = top1_hits[i] as f64 / denom;
        rep.trig_at_lead[i] = trig_hits[i] as f64 / denom;
    }

    let total_els_ms: f64 = els_all.iter().sum();
    rep.mels_250_ms = total_els_ms / pos_f;
    rep.mels_pre_md_250_ms = els_pre_md_sum / pos_f;
    rep.els_per_pos = els_all.clone();
    if !els_all.is_empty() {
        els_all.sort_by(f64::total_cmp);
        rep.mels_250_p50 = els_all[els_all.len() / 2];
        rep.mels_250_p90 = els_all[(els_all.len() * 9) / 10];
    }

    rep.wpc_t1 = wasted_t1_triggers as f64 / pos_f;
    rep.wpc_t2 = wasted_t2_triggers as f64 / pos_f;
    rep.wpr_t1 = if total_t1_triggers > 0 { wasted_t1_triggers as f64 / total_t1_triggers as f64 } else { 0.0 };

    let wasted_kb = wasted_t1_triggers as f64 * KB_T1 + wasted_t2_triggers as f64 * KB_T2;
    let total_saved_s = (total_els_ms / 1000.0).max(1e-6);
    rep.wasted_kb_per_saved_s = wasted_kb / total_saved_s;

    rep.passthrough_fpr = if traversed_total > 0 { traversed_fp_t1 as f64 / traversed_total as f64 } else { 0.0 };
    rep.passthrough_t2_fpr = if traversed_total > 0 { traversed_fp_t2 as f64 / traversed_total as f64 } else { 0.0 };

    for ci in 0..6 {
        let c = rep.neg_counts_by_class[ci];
        rep.neg_fpr_by_class[ci] = if c > 0 { rep.neg_triggers_by_class[ci] as f64 / c as f64 } else { 0.0 };
    }

    rep.brier_score = if brier_n > 0 { brier_sum / brier_n as f64 } else { 0.0 };
    rep.ece = compute_equal_mass_ece(&mut cal_pairs, 15);
    rep
}

fn record_calibration(
    p_null: f64,
    posteriors: &[TargetPosterior],
    true_target: Option<TargetId>,
    brier_sum: &mut f64,
    brier_n: &mut usize,
    cal_pairs: &mut Vec<(f64, f64)>,
) {
    let y_null = if true_target.is_none() { 1.0 } else { 0.0 };
    let mut b = (p_null - y_null).powi(2);
    let mut top_id = None;
    let mut top_p = 0.0;
    for p in posteriors {
        let y = if true_target == Some(p.id) { 1.0 } else { 0.0 };
        b += (p.prob - y).powi(2);
        if p.prob > top_p {
            top_p = p.prob;
            top_id = Some(p.id);
        }
    }
    *brier_sum += b;
    *brier_n += 1;

    // Top-1 predicted target confidence vs correctness (or `1 - p_null` if no cards).
    let pred_conf = top_p.clamp(0.0, 1.0);
    let actual_hit = if top_id.is_some() && top_id == true_target { 1.0 } else { 0.0 };
    cal_pairs.push((pred_conf, actual_hit));
}

/// 15-bin equal-mass Expected Calibration Error (ECE).
fn compute_equal_mass_ece(pairs: &mut [(f64, f64)], n_bins: usize) -> f64 {
    if pairs.is_empty() {
        return 0.0;
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let n = pairs.len();
    let bins = n_bins.min(n).max(1);
    let mut ece = 0.0;
    for b in 0..bins {
        let start = (b * n) / bins;
        let end = ((b + 1) * n) / bins;
        if end <= start {
            continue;
        }
        let len = (end - start) as f64;
        let avg_p: f64 = pairs[start..end].iter().map(|x| x.0).sum::<f64>() / len;
        let avg_y: f64 = pairs[start..end].iter().map(|x| x.1).sum::<f64>() / len;
        ece += (len / n as f64) * (avg_p - avg_y).abs();
    }
    ece
}

/// Paired bootstrap 95% confidence interval for `mean(a - b)` over `n_boot` resamples.
#[allow(dead_code)]
pub fn paired_bootstrap_ci95(a: &[f64], b: &[f64], n_boot: usize, seed: u64) -> (f64, f64, f64) {
    let n = a.len().min(b.len());
    if n == 0 {
        return (0.0, 0.0, 0.0);
    }
    let diffs: Vec<f64> = (0..n).map(|i| a[i] - b[i]).collect();
    let mean = diffs.iter().sum::<f64>() / n as f64;
    let mut rng = super::generator::Rng::from_seed(seed);
    let mut means = Vec::with_capacity(n_boot);
    for _ in 0..n_boot {
        let mut s = 0.0;
        for _ in 0..n {
            s += diffs[rng.usize(n)];
        }
        means.push(s / n as f64);
    }
    means.sort_by(f64::total_cmp);
    let lo = means[(n_boot as f64 * 0.025) as usize];
    let hi = means[((n_boot as f64 * 0.975) as usize).min(n_boot - 1)];
    (mean, lo, hi)
}

/// Print a compact comparison table for all evaluated models.
pub fn print_report_table(reports: &[EvalReport]) {
    println!(
        "\n{:<22} | {:>6} | {:>6} | {:>7} | {:>7} | {:>5} | {:>5} | {:>6} | {:>6} | {:>5} | {:>5} | {:>5} | {:>5} | {:>5} | {:>5}",
        "Model",
        "HitMD%",
        "HitCk%",
        "MELS250",
        "MELS_MD",
        "WPC1",
        "WPR%",
        "KB/sSv",
        "PassFP",
        "Read%",
        "Chrm%",
        "Scrl%",
        "TrSh%",
        "Brier",
        "ECE"
    );
    println!("{}", "-".repeat(138));
    for r in reports {
        let tr_sh = (r.neg_fpr_by_class[3] + r.neg_fpr_by_class[4]) * 50.0;
        println!(
            "{:<22} | {:>5.1}% | {:>5.1}% | {:>6.1}ms| {:>6.1}ms| {:>5.2} | {:>4.1}% | {:>6.1} | {:>5.1}% | {:>4.1}% | {:>4.1}% | {:>4.1}% | {:>4.1}% | {:>5.3} | {:>5.3}",
            r.label,
            r.hit_rate_pre_md * 100.0,
            r.hit_rate_pre_click * 100.0,
            r.mels_250_ms,
            r.mels_pre_md_250_ms,
            r.wpc_t1,
            r.wpr_t1 * 100.0,
            r.wasted_kb_per_saved_s,
            r.passthrough_fpr * 100.0,
            r.neg_fpr_by_class[0] * 100.0,
            r.neg_fpr_by_class[1] * 100.0,
            r.neg_fpr_by_class[2] * 100.0,
            tr_sh,
            r.brier_score,
            r.ece,
        );
    }

    println!("\nAccuracy@Lead-Time (Top-1% / Triggered%) before MouseDown [300 / 200 / 150 / 100 / 50 ms]:");
    for r in reports {
        println!(
            "  {:<22}: Top1=[{:>4.1}, {:>4.1}, {:>4.1}, {:>4.1}, {:>4.1}]%  Trig=[{:>4.1}, {:>4.1}, {:>4.1}, {:>4.1}, {:>4.1}]%  HoverNoCk={:>4.1}%  ZeroTrigs(Scrl/Trem/Shk)={}/{}/{}",
            r.label,
            r.top1_at_lead[0] * 100.0,
            r.top1_at_lead[1] * 100.0,
            r.top1_at_lead[2] * 100.0,
            r.top1_at_lead[3] * 100.0,
            r.top1_at_lead[4] * 100.0,
            r.trig_at_lead[0] * 100.0,
            r.trig_at_lead[1] * 100.0,
            r.trig_at_lead[2] * 100.0,
            r.trig_at_lead[3] * 100.0,
            r.trig_at_lead[4] * 100.0,
            r.neg_fpr_by_class[5] * 100.0,
            r.neg_triggers_by_class[2],
            r.neg_triggers_by_class[3],
            r.neg_triggers_by_class[4],
        );
    }
}
