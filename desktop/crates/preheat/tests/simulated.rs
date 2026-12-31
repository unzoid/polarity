//! Made-up movements: presses, and the many ways to move a pointer without meaning to open anything.
//!
//! `cargo test --release -p polarity-preheat --test simulated -- --nocapture` prints the scores.

#[path = "sim/generator.rs"]
mod generator;
#[path = "sim/layouts.rs"]
mod layouts;
#[path = "sim/score.rs"]
mod score;

use generator::{DeviceProfile, EpisodeKind, SimEvent, generate_corpus};
use layouts::LayoutKind;
use polarity_preheat::{Preheat, Vec2};
use score::{Event, Score, Trial, play};

/// A mouse at rest sends nothing, but the generator keeps trembling. Moves smaller than this are left out.
const TREMBLE_PX: f64 = 3.0;

fn trials() -> Vec<Vec<(EpisodeKind, Trial)>> {
    let sessions = generate_corpus(200_001, &LayoutKind::ALL_OOD_LAYOUTS, &DeviceProfile::ALL, 60, 40);
    let mut page = 0;
    let trial = |episode: generator::Episode| {
        // Each trial is a page of its own, so its cards have names of their own.
        page += 1000;
        let named = |mut cards: Vec<polarity_preheat::Target>| {
            cards.iter_mut().for_each(|card| card.id += page);
            cards
        };
        let is_parked = episode.kind == EpisodeKind::ParkedTremor;
        let mut last: Option<(Vec2, f64)> = None;
        let mut ends_s = 0.0_f64;
        let mut events = Vec::new();
        for event in &episode.events {
            match *event {
                SimEvent::Move { t_s, pos, scroll_dy } => {
                    ends_s = ends_s.max(t_s);
                    let is_still = last.is_some_and(|(at, dy)| at.dist(pos) < TREMBLE_PX && dy == scroll_dy);
                    if is_still && !is_parked {
                        continue;
                    }
                    last = Some((pos, scroll_dy));
                    let cards = (scroll_dy != 0.0).then(|| named(episode.layout.shifted(scroll_dy)));
                    events.push(Event::Move { at_s: t_s, pos, cards });
                }
                SimEvent::Scroll { t_s } => events.push(Event::Scroll { at_s: t_s }),
                SimEvent::Exit { t_s } => events.push(Event::Exit { at_s: t_s }),
                SimEvent::MouseDown { .. } | SimEvent::Click { .. } => {}
            }
        }
        let trial = Trial {
            cards: named(episode.layout.targets.clone()),
            events,
            pressed: episode.clicked_target.map(|id| id + page),
            ends_s: episode.mousedown_s.unwrap_or(ends_s + 0.001),
        };
        (episode.kind, trial)
    };
    let mut trial = trial;
    sessions.into_iter().map(|session| session.into_iter().map(&mut trial).collect()).collect()
}

#[test]
fn presses_find_their_card_loading_and_idle_hands_load_nothing() {
    let sessions = trials();
    let mut presses = Score::default();
    let mut timer = Score::default();
    let mut idle: Vec<(EpisodeKind, Score, usize)> = Vec::new();
    for session in sessions {
        let mut engine = Preheat::new();
        for (kind, trial) in session {
            let trial = [trial];
            if kind.is_positive() {
                play(Some(&mut engine), false, &trial, &mut presses);
                play(None, true, &trial, &mut timer);
                continue;
            }
            let at = idle.iter().position(|(own, ..)| *own == kind).unwrap_or_else(|| {
                idle.push((kind, Score::default(), 0));
                idle.len() - 1
            });
            play(Some(&mut engine), false, &trial, &mut idle[at].1);
            idle[at].2 += 1;
        }
    }
    presses.print("engine");
    timer.print("hover timer");
    for (kind, score, trials) in &idle {
        println!("{:<16} {} of {trials} loaded something", kind.name(), score.trials_with_loads);
    }

    assert!(presses.presses > 1000);
    assert!(presses.ready_part() > 0.90, "{presses:?}");
    assert!(presses.mean_lead_ms() > timer.mean_lead_ms() + 25.0, "{presses:?} {timer:?}");
    assert!(presses.wrong_each() < 1.2, "{presses:?}");
    for (kind, score, trials) in &idle {
        assert!(*trials > 50);
        let loaded = score.trials_with_loads;
        match kind {
            EpisodeKind::ScrollUnderCursor | EpisodeKind::ParkedTremor => assert_eq!(loaded, 0, "{}", kind.name()),
            EpisodeKind::ViolentShake => assert!(loaded * 20 < *trials, "{loaded} of {trials} shakes"),
            EpisodeKind::ReadingScan => assert!(loaded * 5 < *trials, "{loaded} of {trials} readers"),
            _ => {}
        }
    }
}
