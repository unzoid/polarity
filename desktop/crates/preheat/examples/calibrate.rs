//! Offline Seed-Family-A calibration & diagnostic grid search for `polarity-preheat`
//! (strictly disjoint from OOD Seed Family B).
//!
//! Run with:
//! `cargo run --release -p polarity-preheat --example calibrate`

#[path = "../tests/sim/baselines.rs"]
mod baselines;
#[path = "../tests/sim/generator.rs"]
mod generator;
#[path = "../tests/sim/layouts.rs"]
mod layouts;
#[path = "../tests/sim/metrics.rs"]
mod metrics;

use baselines::{Baseline0Hover120ms, Baseline1VelocityCone, Baseline2FittsDwell, PreheatAdapter};
use generator::{DeviceProfile, EpisodeKind, Rng, SimEvent, UserProfile, generate_corpus, generate_episode};
use layouts::LayoutKind;
use metrics::{evaluate_predictor, print_report_table};
use polarity_preheat::{InputFrame, PreheatConfig, PreheatEngine};

fn trace_one_reach() {
    let mut rng = Rng::from_seed(42);
    let user = UserProfile { speed_mult: 1.0, base_dwell_s: 0.11, wrist_bias_c0: 0.0, wrist_bias_c1: 0.0 };
    let ep = generate_episode(
        EpisodeKind::Ballistic,
        LayoutKind::Browse1280,
        DeviceProfile::Mouse125Hz,
        &user,
        1.0,
        &mut rng,
    );
    let goal = ep.clicked_target.unwrap();
    let md_s = ep.mousedown_s.unwrap();
    let cfg = PreheatConfig::default();
    let mut flt = polarity_preheat::filter::PointerFilter::new();
    let mut br = polarity_preheat::bridge::BridgeEngine::new();
    let mut ht = polarity_preheat::tau::HomingTracker::new();
    let mut efm = polarity_preheat::signature::EfmSignatureBank::new();
    let mut eng = PreheatEngine::new(cfg);
    println!("=== X-RAY TRACE: Ballistic Reach (goal={goal}, md={md_s:.3}s) ===");
    for ev in &ep.events {
        if let SimEvent::Move { t_s, pos, .. } = *ev {
            let kin = flt.ingest(pos, t_s, &cfg);
            if !kin.coalesced {
                br.ingest(&kin, 1.0, 0.0, &cfg);
                efm.ingest(kin.pos, kin.dt_s, 0.35, 285.0, kin.stroke_reset, kin.inflection_triggered);
            }
            let frame = InputFrame {
                now_s: t_s,
                viewport_w: ep.layout.viewport_w,
                viewport_h: ep.layout.viewport_h,
                ..Default::default()
            };
            let out = eng.on_mouse_move(pos, &frame, &ep.layout.targets);
            let rel = t_s - 1.0;
            if rel >= 0.390 {
                br.prepare_buckets(&ep.layout.targets, t_s, &cfg);
                ht.update(&kin, &ep.layout.targets);
                efm.extract_global();
                let t6 = ep.layout.targets.iter().find(|t| t.id == goal).unwrap();
                let t7 = ep.layout.targets.iter().find(|t| t.id == 7).unwrap();
                let b6 = br.evaluate_target(t6, t_s, &cfg);
                let b7 = br.evaluate_target(t7, t_s, &cfg);
                let h6 = ht.evaluate(t6, &kin, false, &cfg);
                let e6 = efm.score_target(t6, kin.pos, &cfg);
                let e7 = efm.score_target(t7, kin.pos, &cfg);
                let p6 = eng.score_distribution().iter().find(|p| p.id == goal).map_or(0.0, |p| p.prob);
                println!(
                    "  t={:+.3}s v={:5.1} rd={:5.1} infl={} b6={:+6.2} b7={:+6.2} h6={:+.2} e6={:+.2} e7={:+.2} p6={:.3} p0={:.3}",
                    rel,
                    kin.speed,
                    kin.reach_disp,
                    kin.inflection_triggered,
                    b6.log_bf,
                    b7.log_bf,
                    h6.log_homing,
                    e6,
                    e7,
                    p6,
                    out.p_null
                );
            }
        }
    }
}

fn diagnose_missed_positives(sessions: &[Vec<generator::Episode>]) {
    let cfg = PreheatConfig::default();
    let mut by_dev = [0usize; 3];
    let mut hit_dev = [0usize; 3];
    let mut by_kind = [0usize; 5];
    let mut hit_kind = [0usize; 5];
    let mut miss_examples = 0usize;

    for session in sessions {
        let mut eng = PreheatEngine::new(cfg);
        for ep in session {
            let mut ever_hit = false;
            let mut active = false;
            let mut max_p_goal = 0.0f64;
            let mut min_p_null = 1.0f64;
            let mut last_sup = None;
            let mut last_eta = 0.0f64;
            let mut last_t1_acts = 0usize;
            for ev in &ep.events {
                match ev {
                    SimEvent::Scroll(s) => eng.on_scroll(*s),
                    SimEvent::Move { t_s, pos, scroll_vel_px_s, scroll_dy, newly_revealed } => {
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
                        let out = eng.on_mouse_move(*pos, &frame, &targets);
                        if let Some(gid) = ep.clicked_target {
                            if let Some(tp) = eng.score_distribution().iter().find(|p| p.id == gid)
                                && tp.prob > max_p_goal
                            {
                                max_p_goal = tp.prob;
                                min_p_null = out.p_null;
                                last_eta = tp.eta_s;
                                last_sup = out.suppressed;
                            }
                            for act in out.iter_actions() {
                                match act {
                                    polarity_preheat::Action::Trigger { id, tier, .. }
                                        if tier >= polarity_preheat::Tier::T1Warm =>
                                    {
                                        last_t1_acts += 1;
                                        if id == gid {
                                            ever_hit = true;
                                            active = true;
                                        }
                                    }
                                    polarity_preheat::Action::Cancel { id, from }
                                        if id == gid && from >= polarity_preheat::Tier::T1Warm =>
                                    {
                                        active = false;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    SimEvent::MouseDown { t_s, pos } => {
                        let _ = eng.on_mouse_down(*pos, *t_s, &ep.layout.targets);
                    }
                    SimEvent::Click { t_s, target_id } => {
                        eng.on_click_outcome(*target_id, *t_s, 150);
                    }
                    SimEvent::Exit { t_s } => {
                        let _ = eng.on_mouse_exit(*t_s);
                    }
                }
            }
            if let Some(gid) = ep.clicked_target {
                let di = match ep.device {
                    DeviceProfile::Mouse125Hz => 0,
                    DeviceProfile::Mouse1000Hz => 1,
                    DeviceProfile::TrackpadClutch => 2,
                };
                let ki = EpisodeKind::POSITIVES.iter().position(|&k| k == ep.kind).unwrap();
                by_dev[di] += 1;
                by_kind[ki] += 1;
                if active {
                    hit_dev[di] += 1;
                    hit_kind[ki] += 1;
                } else if miss_examples < 12 {
                    miss_examples += 1;
                    println!(
                        "  MISS #{miss_examples}: kind={:<14} dev={:<14} gid={gid:2} ever_hit={ever_hit:<5} max_p={max_p_goal:.3} p_null={min_p_null:.3} eta={last_eta:.2}s sup={last_sup:?} other_t1s={last_t1_acts}",
                        ep.kind.name(),
                        ep.device.name()
                    );
                }
            }
        }
    }
    println!(
        "  HitMD by device: 125Hz={}/{} ({:.1}%), 1000Hz={}/{}, Trackpad={}/{} ({:.1}%)",
        hit_dev[0],
        by_dev[0],
        100.0 * hit_dev[0] as f64 / by_dev[0].max(1) as f64,
        hit_dev[1],
        by_dev[1],
        hit_dev[2],
        by_dev[2],
        100.0 * hit_dev[2] as f64 / by_dev[2].max(1) as f64,
    );
    for (i, k) in EpisodeKind::POSITIVES.iter().enumerate() {
        println!(
            "  HitMD by class {:<15}: {}/{} ({:.1}%)",
            k.name(),
            hit_kind[i],
            by_kind[i],
            100.0 * hit_kind[i] as f64 / by_kind[i].max(1) as f64
        );
    }
}

fn main() {
    trace_one_reach();

    // Strictly disjoint Seed Family A (Train: 30 sessions x 30 trials = 900 episodes).
    let train_sessions = generate_corpus(
        10_001,
        &LayoutKind::TRAIN_LAYOUTS,
        &[DeviceProfile::Mouse125Hz, DeviceProfile::TrackpadClutch],
        30,
        30,
    );
    println!("\n=== MISSED-POSITIVE DIAGNOSTIC ===");
    diagnose_missed_positives(&train_sessions);

    println!("\n=== SEED FAMILY A CALIBRATION SWEEP (900 train episodes) ===");
    let mut reports = Vec::new();

    let mut b0 = Baseline0Hover120ms::default();
    reports.push(evaluate_predictor("B0:Hover120ms", &mut b0, &train_sessions));
    let mut b1 = Baseline1VelocityCone::default();
    reports.push(evaluate_predictor("B1:LinVelCone", &mut b1, &train_sessions));
    let mut b2 = Baseline2FittsDwell::default();
    reports.push(evaluate_predictor("B2:FittsDwell", &mut b2, &train_sessions));

    let base = PreheatConfig::default();
    let mut eng = PreheatAdapter::new(base);
    reports.push(evaluate_predictor("Default", &mut eng, &train_sessions));

    // Grid focused on keeping crisp w_bridge (~0.90-1.15) for high MELS250 & low ECE,
    // while raising w_hmm + w_null_sig + T1 thresholds to crush ReadingScan, ChromeExit, and PassFP!
    let candidates: [(&str, PreheatConfig); 6] = [
        ("E1:LowBNull+TightT1", {
            let mut c = base;
            c.sigma_cv = 2050.0;
            c.initial_weights = [1.05, 0.95, 0.40, 1.30, 1.15, 0.15, 0.85];
            c.t1_prob_on = 0.48;
            c.t1_p_null_max = 0.34;
            c.t1_top2_sum_min = 0.76;
            c.t1_top2_second_min = 0.28;
            c.t2_prob_on = 0.78;
            c
        }),
        ("E2:SharpCalib1.15", {
            let mut c = base;
            c.sigma_cv = 2100.0;
            c.initial_weights = [1.15, 1.00, 0.42, 1.35, 1.20, 0.10, 0.90];
            c.t1_prob_on = 0.50;
            c.t1_p_null_max = 0.32;
            c.t1_top2_sum_min = 0.78;
            c.t1_top2_second_min = 0.30;
            c.t2_prob_on = 0.78;
            c
        }),
        ("E3:ZeroBNull+T1_52", {
            let mut c = base;
            c.sigma_cv = 2100.0;
            c.initial_weights = [1.10, 1.00, 0.40, 1.35, 1.10, 0.00, 0.85];
            c.t1_prob_on = 0.52;
            c.t1_p_null_max = 0.30;
            c.t1_top2_sum_min = 0.78;
            c.t1_top2_second_min = 0.30;
            c.t2_prob_on = 0.80;
            c
        }),
        ("E4:NegBNull-0.15", {
            let mut c = base;
            c.sigma_cv = 2100.0;
            c.initial_weights = [1.15, 1.05, 0.42, 1.35, 1.15, -0.15, 0.85];
            c.t1_prob_on = 0.54;
            c.t1_p_null_max = 0.28;
            c.t1_top2_sum_min = 0.80;
            c.t1_top2_second_min = 0.30;
            c.t2_prob_on = 0.82;
            c
        }),
        ("E5:BalancedECE+WPC", {
            let mut c = base;
            c.sigma_cv = 2050.0;
            c.initial_weights = [1.10, 1.05, 0.42, 1.35, 1.35, 0.20, 1.05];
            c.t1_prob_on = 0.52;
            c.t1_p_null_max = 0.30;
            c.t1_top2_sum_min = 0.78;
            c.t1_top2_second_min = 0.30;
            c.t2_prob_on = 0.80;
            c
        }),
        ("E6:E5-NoTop2Hedge", {
            let mut c = base;
            c.flags.use_top2_hedge = false;
            c.sigma_cv = 2050.0;
            c.initial_weights = [1.10, 1.05, 0.42, 1.35, 1.35, 0.20, 1.05];
            c.t1_prob_on = 0.52;
            c.t1_p_null_max = 0.30;
            c.t2_prob_on = 0.80;
            c
        }),
    ];

    for (name, cfg) in candidates {
        let mut e = PreheatAdapter::new(cfg);
        reports.push(evaluate_predictor(name, &mut e, &train_sessions));
    }

    print_report_table(&reports);
}
