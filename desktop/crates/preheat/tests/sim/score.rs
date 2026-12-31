//! Plays movements through the engine and counts what was loaded when the button went down.

use polarity_preheat::{Action, Conditions, Preheat, Target, TargetId, Tier, Vec2};

/// About how long a load takes. What is cancelled later than this was done already.
const LOAD_S: f64 = 0.160;
/// A longer head start than this gains nothing.
const MOST_LEAD_MS: f64 = 250.0;
/// The timer on each card in the app, which runs beside the engine.
const HOVER_S: f64 = 0.120;

pub enum Event {
    Move { at_s: f64, pos: Vec2, cards: Option<Vec<Target>> },
    Scroll { at_s: f64 },
    Exit { at_s: f64 },
}

/// The moves from one press to the next, or a stretch without a press.
pub struct Trial {
    pub cards: Vec<Target>,
    pub events: Vec<Event>,
    pub pressed: Option<TargetId>,
    pub ends_s: f64,
}

#[derive(Clone, Copy)]
struct Load {
    id: TargetId,
    from_s: f64,
    to_s: Option<f64>,
}

impl Load {
    /// Whether it was done or still under way at `at_s`.
    fn holds(&self, at_s: f64) -> bool {
        self.to_s.is_none_or(|to_s| to_s >= at_s || to_s - self.from_s >= LOAD_S)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Score {
    pub presses: usize,
    /// Presses on a card whose load had begun.
    pub ready: usize,
    /// Of these, the ones that began before the pointer came to the card.
    pub early: usize,
    pub lead_ms: f64,
    /// Other cards that were loaded, each counted once for a trial.
    pub wrong: usize,
    pub wrong_full: usize,
    /// Trials in which a load began.
    pub trials_with_loads: usize,
}

impl Score {
    fn per_press(&self, count: f64) -> f64 {
        count / self.presses.max(1) as f64
    }

    pub fn ready_part(&self) -> f64 {
        self.per_press(self.ready as f64)
    }

    pub fn mean_lead_ms(&self) -> f64 {
        self.per_press(self.lead_ms)
    }

    pub fn wrong_each(&self) -> f64 {
        self.per_press(self.wrong as f64)
    }

    pub fn print(&self, name: &str) {
        println!(
            "{name:<16} ready {:>5.1}%  before arrival {:>5.1}%  head start {:>5.1} ms  wrong cards {:.2}, in full {:.2}",
            100.0 * self.ready_part(),
            100.0 * self.per_press(self.early as f64),
            self.mean_lead_ms(),
            self.wrong_each(),
            self.per_press(self.wrong_full as f64),
        );
    }
}

fn take(loads: &mut Vec<(Load, Tier)>, actions: Vec<Action>, at_s: f64) {
    for action in actions {
        match action {
            Action::Start { tier: Tier::Local, .. } => {}
            Action::Start { id, tier } => loads.push((Load { id, from_s: at_s, to_s: None }, tier)),
            Action::Cancel { id } => {
                for (load, _) in loads.iter_mut().filter(|(load, _)| load.id == id && load.to_s.is_none()) {
                    load.to_s = Some(at_s);
                }
            }
        }
    }
}

fn hover_loads(trial: &Trial) -> Vec<(Load, Tier)> {
    let mut cards = &trial.cards;
    let mut on: Option<(TargetId, f64)> = None;
    let mut loads = Vec::new();
    let mut leave = |on: Option<(TargetId, f64)>, at_s: f64| {
        if let Some((id, from_s)) = on.filter(|(_, from_s)| at_s - from_s > HOVER_S) {
            loads.push((Load { id, from_s: from_s + HOVER_S, to_s: Some(at_s) }, Tier::Warm));
        }
    };
    for event in &trial.events {
        let Event::Move { at_s, pos, cards: moved } = event else { continue };
        cards = moved.as_ref().unwrap_or(cards);
        let under = cards.iter().find(|card| card.bounds.contains(*pos)).map(|card| card.id);
        if under != on.map(|(id, _)| id) {
            leave(on, *at_s);
            on = under.map(|id| (id, *at_s));
        }
    }
    leave(on, trial.ends_s);
    loads
}

/// `Some(engine)` plays the engine, alone or beside the hover timer. `None` plays the timer alone.
pub fn play(mut engine: Option<&mut Preheat>, has_hover: bool, trials: &[Trial], score: &mut Score) {
    for trial in trials {
        let mut loads = if has_hover { hover_loads(trial) } else { Vec::new() };
        let mut cards = trial.cards.clone();
        let mut arrived_s = f64::INFINITY;
        for event in &trial.events {
            if let Event::Move { at_s, pos, cards: moved } = event {
                if let Some(moved) = moved {
                    cards.clone_from(moved);
                }
                if cards.iter().any(|card| Some(card.id) == trial.pressed && card.bounds.contains(*pos)) {
                    arrived_s = arrived_s.min(*at_s);
                }
            }
            let Some(engine) = engine.as_deref_mut() else { continue };
            match event {
                Event::Move { at_s, pos, .. } => {
                    let done = |load: &Load| load.to_s.is_none() && at_s - load.from_s >= LOAD_S;
                    for (load, _) in loads.iter().filter(|(load, _)| done(load)) {
                        engine.ended(load.id, true);
                    }
                    take(&mut loads, engine.pointer(*pos, *at_s, cards.iter().copied(), &Conditions::default()), *at_s);
                }
                Event::Scroll { at_s } => engine.scrolled(*at_s),
                Event::Exit { at_s } => take(&mut loads, engine.left(), *at_s),
            }
        }
        // Only what had begun before the press counts. The press itself starts a load as well.
        let held = |load: &&(Load, Tier)| load.0.from_s < trial.ends_s && load.0.holds(trial.ends_s);
        if let Some(id) = trial.pressed {
            score.presses += 1;
            let first = loads.iter().filter(held).filter(|(load, _)| load.id == id).map(|(load, _)| load.from_s);
            if let Some(from_s) = first.min_by(f64::total_cmp) {
                score.ready += 1;
                score.early += usize::from(from_s < arrived_s);
                score.lead_ms += ((trial.ends_s - from_s) * 1000.0).min(MOST_LEAD_MS);
            }
        }
        let count = |least: Tier| {
            let mut ids: Vec<_> = loads
                .iter()
                .filter(|(load, tier)| *tier >= least && Some(load.id) != trial.pressed)
                .map(|(load, _)| load.id)
                .collect();
            ids.sort_unstable();
            ids.dedup();
            ids.len()
        };
        score.wrong += count(Tier::Warm);
        score.wrong_full += count(Tier::Full);
        score.trials_with_loads += usize::from(!loads.is_empty());
        if let (Some(engine), Some(id)) = (engine.as_deref_mut(), trial.pressed) {
            engine.pressed(id);
            engine.opened(id, None);
        }
    }
}
