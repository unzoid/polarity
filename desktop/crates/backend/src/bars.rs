//! Cuts black bars that are part of the picture. mpv reads them off every frame, the rules of
//! `polar_player` say which of them are real, and the film is made larger until they are outside of the window.

use polar_player::crop::{CropTracker, CropZoom, Rect, cropdetect_for, cropdetect_reading, zoom_for};
use serde_json::{Value, json};

/// What mpv has to tell for this. The reading of a frame comes before its time.
pub const WATCHED: &[&str] = &["vf-metadata/autocrop", "video-params", "osd-dimensions", "panscan"];

#[derive(Default)]
pub struct Bars {
    is_on: bool,
    /// Counts the films, because each has bars of its own.
    film: u64,
    tracker: CropTracker,
    zoom: CropZoom,
    /// The filter that suits the film, and the one that runs.
    wanted: Option<&'static str>,
    runs: Option<&'static str>,
    /// In pixels of the film, as large as it is shown, and the window.
    size: Option<(i64, i64)>,
    shown: Option<(i64, i64)>,
    window: Option<(i64, i64)>,
    fills: bool,
    reading: Option<Rect>,
}

fn pair(data: &Value, width: &str, height: &str) -> Option<(i64, i64)> {
    let side = |name| data.get(name).and_then(Value::as_i64).filter(|side| *side > 0);
    Some((side(width)?, side(height)?))
}

impl Bars {
    /// Whether bars are cut from now on, and what mpv has to do for that.
    pub fn turn(&mut self, is_on: bool) -> Vec<Value> {
        if self.is_on == is_on {
            return Vec::new();
        }
        self.is_on = is_on;
        // Frames have to pass through the memory of the computer to be read.
        let way = if is_on { "auto-copy-safe" } else { "auto-safe" };
        let mut orders = vec![json!(["set_property", "hwdec", way])];
        orders.extend(self.run());
        if !is_on {
            self.zoom.unsent();
            (self.tracker, self.reading) = (CropTracker::default(), None);
            orders.push(json!(["set_property", "video-zoom", 0]));
        }
        orders
    }

    /// Starts the filter that is wanted, or stops the one that is not.
    fn run(&mut self) -> Option<Value> {
        let wanted = self.wanted.filter(|_| self.is_on);
        if wanted == self.runs {
            return None;
        }
        self.runs = wanted;
        Some(match wanted {
            // It takes the place of one with the same name.
            Some(filter) => json!(["vf", "add", filter]),
            None => json!(["vf", "remove", "@autocrop"]),
        })
    }

    pub fn another_film(&mut self) {
        self.film += 1;
        (self.size, self.shown, self.reading) = (None, None, None);
    }

    /// Hears of a property, and returns what mpv has to do.
    pub fn hear(&mut self, name: &str, data: &Value) -> Option<Value> {
        match name {
            "vf-metadata/autocrop" => self.reading = cropdetect_reading(data),
            "video-params" => {
                (self.size, self.shown) = (pair(data, "w", "h"), pair(data, "dw", "dh"));
                if self.size.is_some() {
                    self.wanted = Some(cropdetect_for(data.get("gamma").and_then(Value::as_str)));
                    return self.run();
                }
            }
            "osd-dimensions" => {
                self.window = pair(data, "w", "h");
                return self.zoom(false);
            }
            "panscan" => {
                self.fills = data.as_f64().is_some_and(|part| part > 0.5);
                return self.zoom(true);
            }
            "time-pos" if self.is_on => {
                let (size, shown) = (self.size?, self.shown?);
                self.tracker.update(self.film, size, shown, self.reading);
                return self.zoom(self.tracker.changed().is_some());
            }
            _ => {}
        }
        None
    }

    fn zoom(&mut self, is_other: bool) -> Option<Value> {
        let (size, shown, window) = (self.size?, self.shown?, self.window?);
        if !self.is_on {
            return None;
        }
        let zoom = zoom_for(self.tracker.bars(self.film), size, shown, window, self.fills);
        self.zoom.next(self.film, window, zoom, is_other).map(|zoom| json!(["set_property", "video-zoom", zoom]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A film with bars above and below, on a screen as wide as its picture.
    #[test]
    fn bars_are_outside_of_a_window_that_has_no_room_for_them() {
        let mut bars = Bars::default();
        bars.another_film();
        let wide = json!({ "w": 2580, "h": 1080 });
        assert_eq!(bars.hear("osd-dimensions", &wide), None);
        let film = json!({ "w": 1920, "h": 1080, "dw": 1920, "dh": 1080, "gamma": "bt.1886" });
        assert_eq!(bars.hear("video-params", &film), None, "nobody wants them cut");
        let orders = bars.turn(true);
        assert!(orders[0][1] == "hwdec" && orders[1][0] == "vf", "{orders:?}");
        let reading = json!({ "lavfi.cropdetect.w": "1920", "lavfi.cropdetect.h": "804", "lavfi.cropdetect.x": "0", "lavfi.cropdetect.y": "138" });
        let mut last = None;
        for frame in 0..200 {
            bars.hear("vf-metadata/autocrop", &reading);
            last = bars.hear("time-pos", &json!(f64::from(frame) / 24.0)).or(last);
        }
        let zoom = last.unwrap()[2].as_f64().unwrap();
        assert!((zoom - (1080.0_f64 / 804.0).log2()).abs() < 0.01, "{zoom}");
        let same = json!({ "w": 1920, "h": 1080 });
        assert_eq!(bars.hear("osd-dimensions", &same).unwrap()[2], json!(0.0), "here they have to stay");
        assert_eq!(bars.turn(false).last().unwrap(), &json!(["set_property", "video-zoom", 0]));
        assert_eq!(bars.hear("osd-dimensions", &wide), None);
    }
}
