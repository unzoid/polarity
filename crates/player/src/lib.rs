//! Platform-independent player rules: mpv allowlists, tuning presets, autocrop
//! detection/tracking/lookahead, scrub thumbnails, and playback helpers.

pub mod allow;
pub mod bars;
pub mod certs;
pub mod crop;
pub mod external;
pub mod frames;
pub mod headers;
pub mod lookahead;
pub mod now_playing;
pub mod png;
pub mod sampler;
pub mod shots;
pub mod thumbs;
pub mod tune;
pub mod turns;
pub mod video_path;

#[cfg(test)]
pub(crate) mod test_util {
    use crate::bars::Measured;
    use crate::crop::Rect;
    use crate::lookahead::Schedule;

    pub const HD: (i64, i64) = (1920, 1080);
    pub const FPS24: f64 = 1.0 / 24.0;
    pub const FULL: Rect = Rect { w: 1920, h: 1080, x: 0, y: 0 };
    pub const SCOPE: Rect = Rect { w: 1920, h: 800, x: 0, y: 140 };

    pub fn rect_v(v: i64) -> Rect {
        Rect { w: 1920, h: 1080 - 2 * v, x: 0, y: v }
    }

    pub fn measured_v(v: i64, crisp: bool) -> Option<Measured> {
        Some(Measured { rect: rect_v(v), crisp: [crisp, crisp, false, false] })
    }

    pub fn crisp_v(v: i64) -> Option<Measured> {
        measured_v(v, v > 0)
    }

    pub fn resolve_searches(s: &mut Schedule, at_frame: impl Fn(usize) -> Option<Measured>) {
        while let Some(mut srch) = s.take_search(1) {
            while let Some(at) = srch.next(FPS24) {
                let n = (at / FPS24 + 1e-9).floor() as usize;
                if let Some(rest) = srch.read(at, n as f64 * FPS24, s.frame_bars(at_frame(n))) {
                    s.push_search(1, rest);
                }
            }
            s.searched(1, &srch, FPS24);
        }
    }
}
