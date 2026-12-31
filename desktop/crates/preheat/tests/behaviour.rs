//! What the engine asks for in the cases the app relies on.

use polarity_preheat::{Action, Conditions, Hold, Preheat, Rect, Target, Tier, Vec2};

const NEAR: u64 = 1;
const FAR: u64 = 2;

fn cards() -> [Target; 2] {
    [
        Target { id: NEAR, bounds: Rect::new(100.0, 100.0, 280.0, 160.0) },
        Target { id: FAR, bounds: Rect::new(900.0, 100.0, 280.0, 160.0) },
    ]
}

/// A hand that goes from the near card to the middle of the far one in 400 ms and slows down on its way.
fn reach(engine: &mut Preheat, from_s: f64, conditions: &Conditions) -> Vec<Action> {
    let mut actions = Vec::new();
    for step in 0..=50 {
        let part = f64::from(step) / 50.0;
        let eased = part * part * (3.0 - 2.0 * part);
        let pos = Vec2::new(240.0 + 800.0 * eased, 180.0);
        actions.extend(engine.pointer(pos, from_s + 0.4 * part, cards(), conditions));
    }
    actions
}

fn started(actions: &[Action], id: u64) -> Option<Tier> {
    actions
        .iter()
        .filter_map(|action| match *action {
            Action::Start { id: own, tier } if own == id => Some(tier),
            _ => None,
        })
        .max()
}

#[test]
fn a_movement_towards_a_card_loads_it_in_full() {
    let actions = reach(&mut Preheat::new(), 0.0, &Conditions::default());
    assert_eq!(started(&actions, FAR), Some(Tier::Full));
    assert!(started(&actions, NEAR).is_none_or(|tier| tier == Tier::Local));
}

#[test]
fn saving_power_leaves_out_the_full_load() {
    let conditions = Conditions { saves_power: true, ..Default::default() };
    assert_eq!(started(&reach(&mut Preheat::new(), 0.0, &conditions), FAR), Some(Tier::Warm));
}

#[test]
fn nothing_starts_while_the_page_is_busy() {
    let calm = Conditions::default();
    for (conditions, hold) in [
        (Conditions { visible_loading: 3, ..calm }, Hold::Loading),
        (Conditions { has_slow_frames: true, ..calm }, Hold::SlowFrames),
        (Conditions { is_rate_limited: true, ..calm }, Hold::RateLimited),
        (Conditions { is_dragging: true, ..calm }, Hold::Dragging),
        (Conditions { is_covered: true, ..calm }, Hold::Covered),
        (Conditions { is_focused: false, ..calm }, Hold::Unfocused),
    ] {
        let mut engine = Preheat::new();
        assert_eq!(reach(&mut engine, 0.0, &conditions), []);
        assert_eq!(engine.forecast().hold, Some(hold));
    }
}

#[test]
fn a_scroll_cancels_what_still_loads_and_keeps_what_is_done() {
    for is_done in [false, true] {
        let mut engine = Preheat::new();
        reach(&mut engine, 0.0, &Conditions::default());
        if is_done {
            engine.ended(FAR, true);
        }
        engine.scrolled(0.41);
        let actions = engine.pointer(Vec2::new(1041.0, 180.0), 0.42, cards(), &Conditions::default());
        let expected: &[Action] = if is_done { &[] } else { &[Action::Cancel { id: FAR }] };
        assert_eq!(actions, expected);
    }
}

#[test]
fn leaving_the_window_cancels_what_still_loads() {
    let mut engine = Preheat::new();
    reach(&mut engine, 0.0, &Conditions::default());
    assert!(engine.left().contains(&Action::Cancel { id: FAR }));
    assert!(!engine.is_wanted(FAR));
}

#[test]
fn a_declined_load_is_asked_for_again_but_not_at_once() {
    let mut engine = Preheat::new();
    let mut asked_s = Vec::new();
    for step in 0..=60 {
        let part = (f64::from(step) / 50.0).min(1.0);
        let eased = part * part * (3.0 - 2.0 * part);
        let now_s = 0.008 * f64::from(step);
        let pos = Vec2::new(240.0 + 800.0 * eased, 180.0);
        let actions = engine.pointer(pos, now_s, cards(), &Conditions::default());
        if started(&actions, FAR).is_some_and(|tier| tier >= Tier::Warm) {
            engine.declined(FAR, now_s);
            asked_s.push(now_s);
        }
    }
    assert!(asked_s.len() >= 2, "{asked_s:?}");
    assert!(asked_s.windows(2).all(|pair| pair[1] - pair[0] >= 0.1), "{asked_s:?}");
}

#[test]
fn a_declined_full_load_leaves_the_smaller_one_to_cancel() {
    let mut engine = Preheat::new();
    engine.focused(NEAR);
    engine.focus_rests(NEAR);
    engine.pressed(NEAR);
    engine.declined(NEAR, 0.0);
    assert!(engine.is_wanted(NEAR));
    engine.focused(FAR);
    assert_eq!(engine.focus_rests(FAR), [Action::Start { id: FAR, tier: Tier::Warm }]);
}

#[test]
fn the_keyboard_loads_a_card_once_it_rests_there() {
    let mut engine = Preheat::new();
    assert_eq!(engine.focused(NEAR), [Action::Start { id: NEAR, tier: Tier::Local }]);
    assert_eq!(engine.focused(FAR), [Action::Start { id: FAR, tier: Tier::Local }]);
    assert_eq!(engine.focus_rests(FAR), [Action::Start { id: FAR, tier: Tier::Warm }]);
    assert_eq!(engine.focus_rests(FAR), []);
    assert_eq!(engine.focused(NEAR), [Action::Cancel { id: FAR }, Action::Start { id: NEAR, tier: Tier::Local }]);
}

#[test]
fn a_press_loads_in_full_and_survives_a_scroll() {
    let mut engine = Preheat::new();
    assert_eq!(engine.pressed(FAR), [Action::Start { id: FAR, tier: Tier::Full }]);
    engine.scrolled(0.0);
    assert_eq!(engine.pointer(Vec2::new(10.0, 10.0), 0.01, cards(), &Conditions::default()), []);
    assert!(engine.is_wanted(FAR));
}

#[test]
fn clicks_and_loads_for_nothing_are_counted() {
    let mut engine = Preheat::new();
    engine.opened(NEAR, Some(180));
    engine.opened(FAR, None);
    engine.wasted(FAR);
    let tally = engine.forecast().tally;
    assert_eq!((tally.hits, tally.misses, tally.wasted, tally.last_lead_ms), (1, 1, 1, 0));
    assert_eq!(tally.leads_ms, [180, 0]);
}
