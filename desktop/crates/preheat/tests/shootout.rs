//! Head-to-Head Dense-Grid Shootout, Leave-One-Out Ablation Ladder & Latency Benchmark (#51).
//!
//! Run with:
//! `cargo test --release -p polarity-preheat --test shootout -- --nocapture`

#[path = "sim/baselines.rs"]
mod baselines;
#[path = "sim/generator.rs"]
mod generator;
#[path = "sim/layouts.rs"]
mod layouts;
#[path = "sim/metrics.rs"]
mod metrics;

use baselines::{Baseline0Hover120ms, Baseline1VelocityCone, Baseline2FittsDwell, PreheatAdapter};
use generator::{DeviceProfile, generate_corpus};
use layouts::{LayoutKind, perf_grid_60};
use metrics::{EvalReport, evaluate_predictor, paired_bootstrap_ci95, print_report_table};
use polarity_preheat::{InputFrame, PreheatConfig, PreheatEngine, Vec2};
use std::time::Instant;

/// Calibrated & ablation-pruned config tuned strictly on Seed Family A (`examples/calibrate.rs`),
/// evaluated strictly OOD on Seed Family B below (zero leakage).
/// Anti-slop kill-switch cuts 3 non-earning features: `efm_depth3`, `use_top2_hedge`, `use_wrist_arc_comp`.
fn calibrated_config() -> PreheatConfig {
    let mut cfg = PreheatConfig::default();
    cfg.flags.efm_depth3 = false;
    cfg.flags.use_top2_hedge = false;
    cfg.flags.use_wrist_arc_comp = false;
    cfg.sigma_cv = 2050.0;
    cfg.initial_weights = [1.10, 0.85, 0.15, 1.35, 1.35, 0.20, 1.05];
    cfg.t1_prob_on = 0.50;
    cfg.t1_p_null_max = 0.32;
    cfg.t2_prob_on = 0.80;
    cfg
}

#[test]
fn dense_grid_head_to_head_shootout_and_ablations() {
    // OOD Seed Family B: 90 sequential user sessions x 40 trials = 3,600 episodes
    // spanning ALL 7 Polarity layouts + ALL 3 devices + ALL 11 positive/negative classes!
    let sessions = generate_corpus(200_001, &LayoutKind::ALL_OOD_LAYOUTS, &DeviceProfile::ALL, 90, 40);
    let total_eps: usize = sessions.iter().map(Vec::len).sum();
    assert!(total_eps >= 3000, "expected >= 3000 OOD episodes, got {total_eps}");

    let mut reports: Vec<EvalReport> = Vec::new();

    // Baselines B0, B1, B2
    let mut b0 = Baseline0Hover120ms::default();
    let r_b0 = evaluate_predictor("B0:Hover120ms", &mut b0, &sessions);
    reports.push(r_b0.clone());

    let mut b1 = Baseline1VelocityCone::default();
    let r_b1 = evaluate_predictor("B1:LinVelCone", &mut b1, &sessions);
    reports.push(r_b1.clone());

    let mut b2 = Baseline2FittsDwell::default();
    let r_b2 = evaluate_predictor("B2:FittsDwell", &mut b2, &sessions);
    reports.push(r_b2.clone());

    // C* Default
    let default_cfg = PreheatConfig::default();
    let mut c_def = PreheatAdapter::new(default_cfg);
    let r_def = evaluate_predictor("C*:Preheat(Default)", &mut c_def, &sessions);
    reports.push(r_def);

    // C* Calibrated (tuned strictly on Seed Family A, evaluated OOD here on Seed Family B)
    let cal_cfg = calibrated_config();
    let mut c_cal = PreheatAdapter::new(cal_cfg);
    let r_cal = evaluate_predictor("C*:Preheat(Calib)", &mut c_cal, &sessions);
    reports.push(r_cal.clone());

    // Leave-One-Out Ablations + Re-Enabled Pruned Features + Theorem B (ERV-BD) vs Theorem A (CV-BD)
    let ablations: [(&str, fn(&mut PreheatConfig)); 8] = [
        ("Abl:-tau_gate", |c| c.flags.use_tau_gate = false),
        ("Abl:-efm_sigs", |c| c.flags.use_efm_signatures = false),
        ("Abl:+efm_depth3", |c| c.flags.efm_depth3 = true),
        ("Abl:-regime_hmm", |c| c.flags.use_regime_hmm = false),
        ("Abl:-online_adapt", |c| c.flags.use_online_adapt = false),
        ("Abl:+wrist_arc", |c| c.flags.use_wrist_arc_comp = true),
        ("Abl:+top2_hedge", |c| c.flags.use_top2_hedge = true),
        ("ThmB:ERV-BD", |c| c.flags.use_erv_bridge = true),
    ];

    for (name, mutate) in ablations {
        let mut cfg = cal_cfg;
        mutate(&mut cfg);
        let mut eng = PreheatAdapter::new(cfg);
        reports.push(evaluate_predictor(name, &mut eng, &sessions));
    }

    println!(
        "\n=== POLARITY PREHEAT OOD SHOOTOUT (N = {} episodes: {} pos / {} neg across 7 Polarity layouts & 3 devices) ===",
        total_eps, r_cal.n_positives, r_cal.n_negatives
    );
    print_report_table(&reports);

    // Paired bootstrap 95% CIs for MELS_250(C* - Baseline) and MELS_MD advantage.
    for (bname, br) in [("B0", &r_b0), ("B1", &r_b1), ("B2", &r_b2)] {
        let (mean, lo, hi) = paired_bootstrap_ci95(&r_cal.els_per_pos, &br.els_per_pos, 500, 991);
        println!("  Bootstrap 95% CI MELS_250(C*_Calib - {bname}): {:+.2} ms  [{:+.2}, {:+.2}] ms", mean, lo, hi);
    }

    // Hard safety & anti-slop gates (#51):
    // 1. ZERO triggers on ScrollUnderCursor, ParkedTremor, and ViolentShake (#37)!
    assert_eq!(
        r_cal.neg_triggers_by_class[2], 0,
        "ScrollUnderCursor MUST produce 0 triggers, got {}",
        r_cal.neg_triggers_by_class[2]
    );
    assert_eq!(
        r_cal.neg_triggers_by_class[3], 0,
        "ParkedTremor MUST produce 0 triggers, got {}",
        r_cal.neg_triggers_by_class[3]
    );
    assert_eq!(
        r_cal.neg_triggers_by_class[4], 0,
        "ViolentShake (#37) MUST produce 0 triggers, got {}",
        r_cal.neg_triggers_by_class[4]
    );
    // 2. Beat B0, B1, B2 on Top-1 Accuracy @ 150 ms lead time, Brier Score, and Wasted Prefetches per Click!
    assert!(
        r_cal.top1_at_lead[2] > r_b0.top1_at_lead[2]
            && r_cal.top1_at_lead[2] > r_b1.top1_at_lead[2]
            && r_cal.top1_at_lead[2] > r_b2.top1_at_lead[2],
        "C* must beat all baselines on Top1@150ms: C*={:.3} vs B0={:.3} B1={:.3} B2={:.3}",
        r_cal.top1_at_lead[2],
        r_b0.top1_at_lead[2],
        r_b1.top1_at_lead[2],
        r_b2.top1_at_lead[2]
    );
    assert!(
        r_cal.wpc_t1 < r_b0.wpc_t1 && r_cal.wpc_t1 < r_b1.wpc_t1 && r_cal.wpc_t1 < r_b2.wpc_t1,
        "C* must have strictly lower WPC than B0/B1/B2"
    );
    assert!(
        r_cal.brier_score < r_b0.brier_score
            && r_cal.brier_score < r_b1.brier_score
            && r_cal.brier_score < r_b2.brier_score,
        "C* must beat B0/B1/B2 on Brier calibration score"
    );
    assert!(r_cal.mels_pre_md_250_ms > r_b0.mels_pre_md_250_ms, "C* must beat B0 on pre-MouseDown MELS");
}

#[test]
fn latency_benchmark_k60_p50_p99() {
    let mut cfg = calibrated_config();
    cfg.flags.score_every_event = true;
    let mut eng = PreheatEngine::new(cfg);
    let targets = perf_grid_60();

    // Warm up stroke & Morrison filter.
    for i in 0..20 {
        let t = i as f64 * 0.008;
        let _ = eng.on_mouse_move(
            Vec2::new(100.0 + i as f64 * 14.0, 200.0 + i as f64 * 7.0),
            &InputFrame { now_s: t, viewport_w: 1920.0, viewport_h: 1080.0, ..Default::default() },
            &targets,
        );
    }

    let n_samples = 2_000usize;
    let mut samples_us = Vec::with_capacity(n_samples);
    for i in 0..n_samples {
        let t = 0.20 + i as f64 * 0.008;
        let angle = i as f64 * 0.05;
        let pos = Vec2::new(600.0 + 280.0 * angle.cos(), 460.0 + 180.0 * angle.sin());
        let frame = InputFrame { now_s: t, viewport_w: 1920.0, viewport_h: 1080.0, ..Default::default() };
        let t0 = Instant::now();
        let _ = eng.on_mouse_move(pos, &frame, &targets);
        samples_us.push(t0.elapsed().as_secs_f64() * 1e6);
    }
    samples_us.sort_by(f64::total_cmp);
    let p50 = samples_us[n_samples / 2];
    let p95 = samples_us[(n_samples * 95) / 100];
    let p99 = samples_us[(n_samples * 99) / 100];
    println!(
        "\n=== K=60 PER-EVENT LATENCY (score_every_event=true, N={n_samples}) ===\n  p50 = {p50:.2} us | p95 = {p95:.2} us | p99 = {p99:.2} us"
    );
    if !cfg!(debug_assertions) {
        assert!(p99 < 50.0, "release p99 latency {p99:.2} us exceeded 50 us target");
    }
}
