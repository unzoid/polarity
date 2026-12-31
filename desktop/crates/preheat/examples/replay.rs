//! Plays recordings of real people through the engine, with a grid of cards laid under each press.
//!
//! `cargo run --release -p polarity-preheat --example replay -- <folder>`
//!
//! The folder holds `*.csv` files, each a session of one person, with the columns `client timestamp` in
//! milliseconds, `button`, `state`, `x` and `y`. The SapiMouse set of the Sapientia University has this form. The
//! constants of the engine come from its files 1, 3, 5 and so on in order of name. Only the others are played here.

#[path = "../tests/sim/score.rs"]
#[allow(dead_code)] // Recordings hold no scrolls.
mod score;

use polarity_preheat::{Preheat, Rect, Target, Vec2};
use score::{Event, Score, Trial, play};
use std::path::{Path, PathBuf};

/// The bar at the top of the window. The recordings are moved down by it.
const BAR: f64 = 80.0;
/// The width, the height and the gaps of the cards on the pages of the app.
const GRIDS: [[f64; 4]; 6] = [
    [285.0, 160.0, 20.0, 20.0],
    [224.0, 126.0, 20.0, 20.0],
    [285.0, 160.0, 20.0, 82.0],
    [159.0, 89.0, 14.0, 14.0],
    [211.0, 119.0, 14.0, 14.0],
    [352.0, 198.0, 20.0, 20.0],
];

struct Row {
    at_s: f64,
    state: String,
    pos: Vec2,
}

fn sessions(folder: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            sessions(&path, found)?;
        } else if path.to_string_lossy().ends_with("3min.csv") {
            found.push(path);
        }
    }
    Ok(())
}

fn row(line: &str) -> Option<Row> {
    let mut parts = line.split(',').map(str::trim);
    let at_s = parts.next()?.parse::<f64>().ok()? / 1000.0;
    let state = parts.nth(1)?.to_owned();
    let pos = Vec2::new(parts.next()?.parse().ok()?, parts.next()?.parse::<f64>().ok()? + BAR);
    Some(Row { at_s, state, pos })
}

/// The grid that has `pressed` at a place in one of its cards that depends on `seed` alone.
fn grid(pressed: Vec2, window: Vec2, seed: usize) -> (Vec<Target>, u64) {
    let part = |step: f64| (0.5 + seed as f64 * step).fract();
    let [w, h, gap_x, gap_y] = GRIDS[seed % GRIDS.len()];
    let first = pressed - Vec2::new(part(0.618_034) * w, part(0.754_878) * h);
    let mut cards = Vec::new();
    for down in -20_i32..20 {
        for on in -20_i32..20 {
            let bounds =
                Rect::new(first.x + f64::from(on) * (w + gap_x), first.y + f64::from(down) * (h + gap_y), w, h);
            if bounds.right() > 0.0 && bounds.x < window.x && bounds.bottom() > BAR && bounds.y < window.y {
                cards.push(Target { id: name(seed, down, on), bounds });
            }
        }
    }
    (cards, name(seed, 0, 0))
}

fn name(seed: usize, down: i32, on: i32) -> u64 {
    seed as u64 * 10_000 + ((down + 20) * 40 + on + 20) as u64 + 1
}

fn trials(path: &Path, seed: &mut usize) -> std::io::Result<Vec<Trial>> {
    let text = std::fs::read_to_string(path)?;
    let rows: Vec<Row> = text.lines().filter_map(row).collect();
    let window = rows.iter().fold(Vec2::ZERO, |most, row| Vec2::new(most.x.max(row.pos.x), most.y.max(row.pos.y)));
    let mut trials = Vec::new();
    let mut moves: Vec<(f64, Vec2)> = Vec::new();
    for row in rows {
        if row.state == "Move" {
            moves.push((row.at_s, row.pos));
            continue;
        }
        let moves = std::mem::take(&mut moves);
        let is_far = moves.iter().any(|(_, pos)| pos.dist(moves[0].1) > 60.0);
        if row.state != "Pressed" || moves.len() < 5 || !is_far {
            continue;
        }
        *seed += 1;
        let (cards, pressed) = grid(row.pos, window + Vec2::new(40.0, 40.0), *seed);
        trials.push(Trial {
            cards,
            events: moves.into_iter().map(|(at_s, pos)| Event::Move { at_s, pos, cards: None }).collect(),
            pressed: Some(pressed),
            ends_s: row.at_s,
        });
    }
    Ok(trials)
}

fn main() -> std::io::Result<()> {
    let Some(folder) = std::env::args_os().nth(1) else {
        eprintln!("Give the folder with the recordings.");
        std::process::exit(2);
    };
    let mut found = Vec::new();
    sessions(Path::new(&folder), &mut found)?;
    found.sort();
    let [mut timer, mut engine, mut both] = [Score::default(), Score::default(), Score::default()];
    let mut seed = 0;
    for path in found.iter().skip(1).step_by(2) {
        let trials = trials(path, &mut seed)?;
        play(None, true, &trials, &mut timer);
        play(Some(&mut Preheat::new()), false, &trials, &mut engine);
        play(Some(&mut Preheat::new()), true, &trials, &mut both);
    }
    println!("{} presses by {} people", engine.presses, found.len() / 2);
    timer.print("hover timer");
    engine.print("engine");
    both.print("both, as the app");
    Ok(())
}
