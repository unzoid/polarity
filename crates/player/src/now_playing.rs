//! Tracks mpv playback properties and decides when OS Now Playing controls need an update.

use serde::Serialize;
use serde_json::Value;

const JUMP_PLAYING: f64 = 1.5;
const JUMP_PAUSED: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Playback {
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
    pub rate: f64,
}

#[derive(Debug)]
pub struct Tracker {
    paused: bool,
    ended: bool,
    seeking: bool,
    position: f64,
    duration: f64,
    speed: f64,
    told: Option<(Playback, f64)>,
}

impl Default for Tracker {
    fn default() -> Self {
        Tracker::new()
    }
}

impl Tracker {
    pub const fn new() -> Self {
        Tracker { paused: false, ended: false, seeking: false, position: 0.0, duration: 0.0, speed: 1.0, told: None }
    }

    pub fn current(&self) -> Playback {
        let playing = !self.paused && !self.ended;
        Playback {
            playing,
            position: self.position,
            duration: self.duration,
            rate: if playing { self.speed } else { 0.0 },
        }
    }

    pub fn observe(&mut self, name: &str, data: &Value, now: f64) -> Option<Playback> {
        match name {
            "pause" => self.paused = data.as_bool()?,
            "eof-reached" => self.ended = data.as_bool().unwrap_or(false),
            "seeking" => self.seeking = data.as_bool().unwrap_or(false),
            "duration" => self.duration = data.as_f64().filter(|d| d.is_finite() && *d > 0.0).unwrap_or(0.0),
            "speed" => self.speed = data.as_f64().filter(|s| s.is_finite() && *s > 0.0)?,
            "time-pos" => self.position = data.as_f64().filter(|t| t.is_finite())?.max(0.0),
            _ => return None,
        }
        self.due(now)
    }

    fn due(&mut self, now: f64) -> Option<Playback> {
        let next = self.current();
        let stale = match self.told {
            None => true,
            Some((told, at)) => {
                let counted = told.position + (now - at).max(0.0) * told.rate;
                let jump = if next.playing { JUMP_PLAYING } else { JUMP_PAUSED };
                told.playing != next.playing
                    || told.rate != next.rate
                    || told.duration != next.duration
                    || (!self.seeking && (self.position - counted).abs() > jump)
            }
        };
        stale.then(|| {
            self.told = Some((next, now));
            next
        })
    }

    pub fn forget(&mut self) {
        self.told = None;
    }

    pub fn reset(&mut self) {
        *self = Tracker::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn playing() -> Tracker {
        let mut t = Tracker::default();
        t.observe("pause", &json!(false), 0.0);
        t.observe("duration", &json!(1200.0), 0.0);
        t.observe("time-pos", &json!(10.0), 0.0);
        t
    }

    #[test]
    fn tells_initial_state_and_skips_steady_ticks() {
        let told = Tracker::default().observe("pause", &json!(false), 0.0).unwrap();
        assert!(told.playing && told.rate == 1.0);
        let mut t = playing();
        for i in 0..20 {
            assert_eq!(t.observe("time-pos", &json!(11.0 + i as f64 * 0.25), i as f64 * 0.25), None);
        }
    }

    #[test]
    fn tells_pause_play_speed_and_end() {
        let mut t = playing();
        let paused = t.observe("pause", &json!(true), 1.0).unwrap();
        assert!(!paused.playing && paused.rate == 0.0);
        assert!(t.observe("pause", &json!(false), 5.0).unwrap().playing);
        assert_eq!(t.observe("speed", &json!(1.5), 6.0).unwrap().rate, 1.5);
        assert_eq!(t.observe("speed", &json!(1.5), 7.0), None);
        assert!(!t.observe("eof-reached", &json!(true), 8.0).unwrap().playing);
    }

    #[test]
    fn tells_seeks_stalls_and_paused_seeks() {
        let mut t = playing();
        assert_eq!(t.observe("seeking", &json!(true), 1.0), None);
        assert_eq!(t.observe("time-pos", &json!(600.0), 1.1), None);
        assert_eq!(t.observe("seeking", &json!(false), 1.2).unwrap().position, 600.0);

        let mut t = playing();
        assert_eq!(t.observe("time-pos", &json!(11.0), 1.0), None);
        assert_eq!(t.observe("time-pos", &json!(11.0), 2.0), None);
        assert_eq!(t.observe("time-pos", &json!(11.0), 3.0).unwrap().position, 11.0);

        let mut t = playing();
        t.observe("pause", &json!(true), 1.0);
        t.observe("time-pos", &json!(10.0), 1.0);
        assert_eq!(t.observe("time-pos", &json!(10.2), 2.0), None);
        assert_eq!(t.observe("time-pos", &json!(40.0), 3.0).unwrap().position, 40.0);
    }

    #[test]
    fn ignores_invalid_values_and_supports_forget_and_reset() {
        let mut t = playing();
        let before = t.current();
        for (name, val) in
            [("time-pos", Value::Null), ("speed", json!(0)), ("pause", Value::Null), ("volume", json!(50))]
        {
            assert_eq!(t.observe(name, &val, 1.0), None);
        }
        assert_eq!(t.current(), before);
        assert_eq!(t.observe("duration", &Value::Null, 1.0).unwrap().duration, 0.0);
        t.forget();
        assert!(t.observe("time-pos", &json!(10.1), 0.1).is_some());
        t.reset();
        assert_eq!(t.current().position, 0.0);
    }
}
