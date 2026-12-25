//! Where subtitles stand on the picture.
//!
//! mpv only knows how high subtitles are, and has one place for a second language. Everything else is drawn by its
//! layer for words over the film, which looks the same because it gets the same style (`look` in `player.rs`):
//!
//! - Subtitles without a style of their own, once somebody has moved them.
//! - The second language, always.
//!
//! Subtitles with a style of their own, such as those of anime, stay with mpv, as only it draws them right. They can
//! go up and down.
//!
//! All lengths are parts of a window that is 720 high, as mpv counts them.

use crate::player::IpcData;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const HIGH: f64 = 720.0;
/// How high a line is, and how far mpv keeps words from the edge.
pub const LINE: f64 = 52.0;
pub const MARGIN: f64 = 34.0;
/// Words that are moved come this close to the edge of the window.
pub const EDGE: f64 = 10.0;
/// Room for a second language below the first, so that the first one stands still.
const KEPT_LINES: usize = 2;

/// What mpv has to tell for this.
pub const WATCHED: &[&str] =
    &["sub-text/ass-full", "sub-text/ass", "sub-text", "secondary-sub-text", "sub-ass-extradata"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    #[default]
    Middle,
    Right,
}

impl Side {
    /// How much of the words is left of their place.
    pub fn part(self) -> f64 {
        f64::from(self as u8) / 2.0
    }
}

/// A place on the picture. More than 1 is in the black bar below it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// Which side of the words is at `x`.
    pub side: Side,
    pub x: f64,
    /// The edge that stays where it is when there are more lines.
    pub y: f64,
    /// That is the upper edge, and more lines go down.
    pub hangs: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Second {
    /// At the top of the window.
    #[default]
    Top,
    At(Spot),
    /// Right above the first language, and wherever that goes. The place of the first is that of both.
    Above,
    Below,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spots {
    /// Nothing is where the file or mpv puts them.
    pub first: Option<Spot>,
    pub second: Second,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    None,
    Plain,
    /// It has a style and places of its own.
    Styled,
    /// Pictures of words, as on a disc.
    Image,
}

/// The window, and the picture in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub width: f64,
    /// Left, top, width and height.
    pub picture: [f64; 4],
}

impl Default for View {
    fn default() -> Self {
        Self { width: 1280.0, picture: [0.0, 0.0, 1280.0, HIGH] }
    }
}

impl View {
    pub fn spot(&self, side: Side, x: f64, y: f64, hangs: bool) -> Spot {
        let [left, top, width, height] = self.picture;
        Spot { side, x: (x - left) / width, y: (y - top) / height, hangs }
    }

    pub fn at(&self, spot: Spot) -> [f64; 2] {
        let [left, top, width, height] = self.picture;
        [left + spot.x * width, (top + spot.y * height).clamp(EDGE, HIGH - EDGE)]
    }
}

/// How the subtitles of a file with styles stand if nobody moves them.
#[derive(Clone, Debug, PartialEq)]
struct Styled {
    /// Parts of the height of the picture.
    line: f64,
    margin: f64,
    /// Styles whose lines are not at the bottom.
    elsewhere: Vec<String>,
}

impl Default for Styled {
    fn default() -> Self {
        Self { line: 0.07, margin: 0.05, elsewhere: Vec::new() }
    }
}

impl Styled {
    /// Reads the style most lines have out of the head of a file.
    fn read(head: &str) -> Self {
        let mut high = 288.0;
        let mut names: Vec<String> = Vec::new();
        let mut elsewhere = Vec::new();
        let mut found: Option<(bool, f64, f64)> = None;
        for line in head.lines() {
            let Some((name, rest)) = line.split_once(':') else { continue };
            let parts = || rest.split(',').map(str::trim);
            match name.trim() {
                "PlayResY" => high = rest.trim().parse().ok().filter(|high| *high > 0.0).unwrap_or(high),
                "Format" if names.is_empty() => names = parts().map(str::to_lowercase).collect(),
                "Style" => {
                    let of = |wanted: &str| {
                        parts()
                            .nth(names.iter().position(|name| name == wanted)?)
                            .map(|text| text.trim_start_matches('*'))
                    };
                    let number = |wanted: &str| of(wanted)?.parse::<f64>().ok();
                    let (Some(size), Some(margin)) = (number("fontsize"), number("marginv")) else { continue };
                    let is_low = number("alignment").is_some_and(|side| (1.0..=3.0).contains(&side));
                    let is_main = of("name").is_some_and(|name| {
                        ["default", "main", "dialogue"].iter().any(|own| name.to_lowercase().starts_with(own))
                    });
                    if !is_low {
                        elsewhere.extend(of("name").map(str::to_owned));
                    }
                    if is_low && found.is_none_or(|(was_main, ..)| is_main && !was_main) {
                        found = Some((is_main, size, margin));
                    }
                }
                _ => {}
            }
        }
        let Self { line, margin, .. } = Self::default();
        let (line, margin) = found.map_or((line, margin), |(_, size, margin)| (size / high, margin / high));
        Self { line, margin, elsewhere }
    }

    /// The words of those events that stand at the bottom.
    fn low(&self, events: &str) -> String {
        let mut low = Vec::new();
        for event in events.lines() {
            // Layer, begin, end, style, name, three margins, effect and text.
            let mut parts = event.splitn(10, ',');
            let (style, text) = (parts.nth(3).unwrap_or_default().trim(), parts.nth(5).unwrap_or_default());
            let style = style.trim_start_matches('*');
            let is_moved = ["\\pos", "\\move"].iter().any(|order| text.contains(order));
            let own = text.split("\\an").nth(1).and_then(|rest| rest.chars().next()?.to_digit(10));
            let is_low = own.map_or(!self.elsewhere.iter().any(|name| name == style), |side| side <= 3);
            if is_low && !is_moved {
                low.push(text);
            }
        }
        low.join("\\N")
    }
}

/// The part of the window that nothing else covers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub top: f64,
    pub bottom: f64,
}

impl Default for Room {
    fn default() -> Self {
        Self { top: 0.0, bottom: HIGH }
    }
}

/// Words at a place in the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub side: Side,
    pub x: f64,
    pub y: f64,
    pub hangs: bool,
    pub high: f64,
}

impl Block {
    pub fn top(&self) -> f64 {
        if self.hangs { self.y } else { self.y - self.high }
    }

    pub fn bottom(&self) -> f64 {
        self.top() + self.high
    }

    /// The left edge of so wide a text, which stays in a window of this width.
    pub fn left(&self, wide: f64, window: f64) -> f64 {
        let wide = wide.min(window - 2.0 * EDGE);
        (self.x - wide * self.side.part()).clamp(EDGE, window - EDGE - wide)
    }

    fn is_low(&self) -> bool {
        self.top() + self.bottom() > HIGH
    }
}

/// What mpv has to do now.
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    shows: [bool; 2],
    /// `sub-pos` of both.
    pos: [f64; 2],
    words: String,
}

#[derive(Clone, Default)]
pub struct Placing {
    pub spots: Spots,
    /// Next to the usual size.
    pub scale: f64,
    /// How far up the first ones are that have no place, in hundredths of the height.
    pub raise: f64,
    pub room: Room,
    /// Somebody moves them, and sees others instead.
    pub hides: bool,
    pub view: View,
    /// Of the first language and of the second.
    pub kinds: [Kind; 2],
    /// The first is written as mpv's layer wants it, the second as it is.
    texts: [String; 2],
    /// What is said, of a file that also has songs and signs elsewhere on the picture.
    low: Option<String>,
    /// This mpv tells what is slanted and such.
    tells_style: bool,
    styled: Styled,
    sent: Option<Plan>,
}

/// Words without what mpv is told about them, one string for each line.
fn lines(text: &str) -> Vec<String> {
    let mut plain = String::new();
    let mut inside = false;
    let mut before = ' ';
    for letter in text.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " ").chars() {
        match letter {
            '{' | '}' if before == '\\' && !inside => {
                plain.pop();
                plain.push(letter);
            }
            '{' => inside = true,
            '}' => inside = false,
            '\u{2060}' => {}
            _ if !inside => plain.push(letter),
            _ => {}
        }
        before = letter;
    }
    plain.lines().map(|line| line.trim().to_owned()).filter(|line| !line.is_empty()).collect()
}

/// About how wide a text is, next to the height of its lines.
fn width_of(line: &str) -> f64 {
    line.chars()
        .map(|letter| match letter as u32 {
            0x1100..=0x11ff | 0x2e80..=0xd7ff | 0xf900..=0xfaff | 0xff00..=0xff60 => 0.76,
            _ if letter.is_whitespace() => 0.21,
            _ => 0.41,
        })
        .sum()
}

/// Words for mpv's layer that hold nothing it takes for an order.
fn escaped(text: &str) -> String {
    let text = text.trim().replace('\\', "\\\u{2060}").replace('{', "\\{").replace('}', "\\}");
    text.replace("\r\n", "\n").replace('\n', "\\N")
}

impl Placing {
    pub fn new(spots: Spots, scale: f64, raise: f64) -> Self {
        Self { spots, scale, raise, ..Self::default() }
    }

    pub fn line(&self) -> f64 {
        LINE * self.scale
    }

    /// What is written now, without its style.
    pub fn words(&self) -> [Vec<String>; 2] {
        let first = self.low.as_ref().filter(|_| self.kinds[0] == Kind::Styled).unwrap_or(&self.texts[0]);
        [first, &self.texts[1]].map(|text| lines(text))
    }

    /// Hears of a message of mpv. The orders that follow from it are in [`Self::orders`].
    pub(crate) fn hear(&mut self, event: &str, name: Option<&str>, data: &IpcData) -> bool {
        if event == "start-file" {
            (self.kinds, self.texts, self.styled, self.low) = Default::default();
            return true;
        }
        let text = || data.as_str().unwrap_or_default().to_owned();
        match name {
            Some("sub-text/ass-full") => self.low = data.as_str().map(|events| self.styled.low(events)),
            Some("sub-text/ass") => {
                let Some(text) = data.as_str() else { return false };
                (self.tells_style, self.texts[0]) = (true, text.replace("\r\n", "\n").replace('\n', "\\N"));
            }
            // All that older ones tell. It comes after the other.
            Some("sub-text") if self.tells_style && data.as_str().is_some() => return false,
            Some("sub-text") => self.texts[0] = escaped(&text()),
            Some("secondary-sub-text") => self.texts[1] = text(),
            Some("sub-ass-extradata") => self.styled = data.as_str().map(Styled::read).unwrap_or_default(),
            Some("osd-dimensions") => {
                let side = |name: &str| data.as_value().get(name).and_then(Value::as_f64).unwrap_or(0.0);
                let [width, height] = ["w", "h"].map(side);
                let [left, right, top, bottom] = ["ml", "mr", "mt", "mb"].map(side);
                let picture = [left, top, width - left - right, height - top - bottom];
                if height <= 0.0 || picture[2] <= 0.0 || picture[3] <= 0.0 {
                    return false;
                }
                let unit = HIGH / height;
                self.view = View { width: width * unit, picture: picture.map(|side| side * unit) };
            }
            Some("track-list") => {
                self.kinds = Default::default();
                for track in data.as_value().as_array().into_iter().flatten() {
                    let is = |key: &str| track.get(key).and_then(Value::as_bool).unwrap_or(false);
                    if track.get("type").and_then(Value::as_str) != Some("sub") || !is("selected") {
                        continue;
                    }
                    let is_second = track.get("main-selection").and_then(Value::as_i64) == Some(1);
                    self.kinds[usize::from(is_second)] = match track.get("codec").and_then(Value::as_str) {
                        Some("ass" | "ssa") => Kind::Styled,
                        Some("hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub") => Kind::Image,
                        _ => Kind::Plain,
                    };
                }
            }
            _ => return false,
        }
        true
    }

    /// The lowest place of the first ones and the height their place is counted from, as mpv does that.
    fn range(&self) -> [f64; 2] {
        let [_, top, _, height] = self.picture();
        match self.kinds[0] {
            Kind::Styled => [top + height * (1.0 - self.styled.margin), top],
            // It moves by parts of the window, and nobody knows where in its picture the words are.
            Kind::Image => [top + height * 0.95, top + height * 0.95 - HIGH],
            Kind::None | Kind::Plain => [HIGH - MARGIN * self.scale, 0.0],
        }
    }

    /// Where the lower edge of the first ones is before somebody raises them.
    pub fn lowest(&self) -> f64 {
        self.range()[0]
    }

    fn picture(&self) -> [f64; 4] {
        self.view.picture
    }

    /// How high one line of the first ones is.
    pub fn first_line(&self) -> f64 {
        match self.kinds[0] {
            Kind::Styled => self.styled.line * self.picture()[3] * self.scale,
            _ => self.line(),
        }
    }

    /// Where the first ones are if nobody has moved them, as their lower edge.
    pub fn usual(&self) -> f64 {
        let [bottom, top] = self.range();
        bottom - (bottom - top) * self.raise / 100.0
    }

    fn block(&self, spot: Spot, high: f64) -> Block {
        let [x, y] = self.view.at(spot);
        Block { side: spot.side, x, y, hangs: spot.hangs, high }
    }

    /// Both are one text for mpv's layer, so that they never lie on each other.
    fn is_one(&self) -> bool {
        self.is_pair() && self.kinds[0] == Kind::Plain && self.kinds[1] != Kind::Image
    }

    pub fn is_pair(&self) -> bool {
        self.kinds[1] != Kind::None && matches!(self.spots.second, Second::Above | Second::Below)
    }

    /// Whether they can go to the left and to the right as well.
    pub fn goes_sideways(&self, index: usize) -> bool {
        match index {
            // They go where the first ones go.
            1 if self.is_pair() => self.goes_sideways(0),
            0 => self.kinds[0] == Kind::Plain,
            _ => self.kinds[1] != Kind::Image,
        }
    }

    /// Where both languages are if they are so high.
    pub fn blocks(&self, highs: [f64; 2]) -> [Block; 2] {
        let usual = |y, hangs, high| Block { side: Side::Middle, x: self.view.width / 2.0, y, hangs, high };
        let mut one = match self.spots.first {
            Some(spot) => self.block(spot, highs[0]),
            None => usual(self.usual(), false, highs[0]),
        };
        let mut other = match self.spots.second {
            Second::At(spot) => self.block(spot, highs[1]),
            _ => usual(MARGIN * self.scale, true, highs[1]),
        };
        if self.is_pair() {
            other = Block { high: highs[1], ..one.clone() };
            match (self.spots.second == Second::Above, one.hangs) {
                (true, true) => one.y += highs[1],
                (true, false) => other.y = one.top(),
                (false, true) => other.y = one.bottom(),
                (false, false) => {
                    let kept = if self.is_one() { 0.0 } else { KEPT_LINES as f64 * self.line() };
                    one.y -= highs[1].max(kept);
                    (other.y, other.hangs) = (one.y, true);
                }
            }
        }
        // What covers the film pushes them away, and all that are low together.
        let blocks = [one, other];
        let there = || blocks.iter().zip(self.kinds).filter(|(_, kind)| *kind != Kind::None).map(|(block, _)| block);
        let up = there().filter(|block| block.is_low()).map(|block| block.bottom() - self.room.bottom);
        let down = there().filter(|block| !block.is_low()).map(|block| self.room.top - block.top());
        let (up, down) = (up.fold(0.0, f64::max), down.fold(0.0, f64::max));
        blocks.map(|block| Block { y: block.y + if block.is_low() { -up } else { down }, ..block })
    }

    fn plan(&self) -> Plan {
        let written = self.words();
        let line = self.line();
        let [first, second] = self.kinds;
        let count = |lines: &Vec<String>| lines.len() as f64;
        let highs = [count(&written[0]) * self.first_line(), count(&written[1]) * line];
        let is_one = self.is_one();
        let is_drawn = first == Kind::Plain && (is_one || self.spots.first.is_some());
        let [one, other] = self.blocks(highs);

        let [bottom, top] = self.range();
        let part = |block: &Block, [bottom, top]: [f64; 2]| {
            let pos = 100.0 - 100.0 * (bottom - block.bottom()) / (bottom - top);
            (pos.clamp(0.0, 150.0) * 100.0).round() / 100.0
        };
        // mpv has them at the top at 0.
        let second_pos = match self.spots.second {
            _ if second != Kind::Image => 0.0,
            Second::Top => 0.0,
            _ => {
                let low = self.picture()[1] + self.picture()[3] * 0.95;
                part(&other, [low, low - HIGH])
            }
        };
        let mut words = String::new();
        let mut write = |block: &Block, texts: &[&str], widest: f64| {
            let texts: Vec<_> = texts.iter().copied().filter(|text| !text.trim().is_empty()).collect();
            if texts.is_empty() {
                return;
            }
            let wide = widest * line;
            let x = block.left(wide, self.view.width) + wide.min(self.view.width - 2.0 * EDGE) * block.side.part();
            let corner = if block.hangs { 7 } else { 1 } + block.side as u8;
            words.push_str(&format!("{{\\an{corner}\\pos({x:.1},{:.1})\\q0}}{}\n", block.y, texts.join("{\\r}\\N")));
        };
        let widest = |all: &[&Vec<String>]| {
            all.iter().flat_map(|lines| lines.iter()).map(|line| width_of(line)).fold(0.0, f64::max)
        };
        let own = self.texts[0].trim();
        let next = if matches!(second, Kind::Image | Kind::None) { String::new() } else { escaped(&self.texts[1]) };
        let next = next.as_str();
        if !self.hides {
            if is_one {
                let is_above = self.spots.second == Second::Above;
                let texts = if is_above { [next, own] } else { [own, next] };
                let hangs = self.spots.first.is_some_and(|spot| spot.hangs);
                let y = if hangs { one.top().min(other.top()) } else { one.bottom().max(other.bottom()) };
                write(&Block { y, hangs, ..one.clone() }, &texts, widest(&[&written[0], &written[1]]));
            } else {
                if is_drawn {
                    write(&one, &[own], widest(&[&written[0]]));
                }
                write(&other, &[next], widest(&[&written[1]]));
            }
        }
        Plan {
            shows: [!self.hides && !is_drawn, !self.hides && second == Kind::Image],
            pos: [part(&one, [bottom, top]), second_pos],
            words,
        }
    }

    /// What mpv does not know yet.
    pub fn orders(&mut self) -> Vec<Value> {
        let plan = self.plan();
        let sent = self.sent.take();
        let mut orders = Vec::new();
        let is_other = |same: fn(&Plan, &Plan) -> bool| sent.as_ref().is_none_or(|sent| !same(sent, &plan));
        let set = |name: &str, value: Value| json!(["set_property", name, value]);
        // First what moves, then what is seen.
        if is_other(|one, other| one.pos[0] == other.pos[0]) {
            orders.push(set("sub-pos", json!(plan.pos[0])));
        }
        if is_other(|one, other| one.pos[1] == other.pos[1]) {
            orders.push(set("secondary-sub-pos", json!(plan.pos[1])));
        }
        if is_other(|one, other| one.words == other.words) {
            let format = if plan.words.is_empty() { "none" } else { "ass-events" };
            orders.push(json!({
                "name": "osd-overlay", "id": 1, "format": format, "data": plan.words,
                "res_x": self.view.width.round() as i64, "res_y": HIGH as i64,
            }));
        }
        for (index, name) in ["sub-visibility", "secondary-sub-visibility"].into_iter().enumerate() {
            if sent.as_ref().is_none_or(|sent| sent.shows[index] != plan.shows[index]) {
                orders.push(set(name, json!(plan.shows[index])));
            }
        }
        self.sent = Some(plan);
        orders
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> IpcData {
        IpcData::Text(text.into())
    }

    fn placing(first: &str, second: &str, spots: Spots) -> Placing {
        let mut placing = Placing::new(spots, 1.0, 0.0);
        let tracks = json!([
            { "type": "sub", "selected": true, "main-selection": 0, "codec": first },
            { "type": "sub", "selected": !second.is_empty(), "main-selection": 1, "codec": second },
        ]);
        placing.hear("property-change", Some("track-list"), &IpcData::Json(tracks));
        placing.hear("property-change", Some("sub-text/ass"), &text("{\\i1}One{\\i0}"));
        placing.hear("property-change", Some("secondary-sub-text"), &text("Two\nlines"));
        placing
    }

    /// Where the words of a line are, as `an`, x and y, and what they are.
    fn drawn(plan: &Plan) -> Vec<(u8, f64, f64, String)> {
        let read = |line: &str| {
            let (head, words) = line.split_once("\\q0}")?;
            let (corner, place) = head.strip_prefix("{\\an")?.split_once("\\pos(")?;
            let (x, y) = place.trim_end_matches(')').split_once(',')?;
            Some((corner.parse().ok()?, x.parse().ok()?, y.parse().ok()?, words.to_owned()))
        };
        plan.words.lines().map(|line| read(line).expect("a line for mpv")).collect()
    }

    #[test]
    fn subtitles_nobody_moved_stay_with_mpv() {
        let mut placing = placing("subrip", "", Spots::default());
        placing.raise = 12.0;
        let plan = placing.plan();
        assert_eq!((plan.shows[0], plan.pos[0], plan.words.as_str()), (true, 88.0, ""));
        placing.room = Room { top: 80.0, bottom: 600.0 };
        let raised = placing.plan().pos[0];
        assert!((raised / 100.0 * (HIGH - MARGIN) - 600.0).abs() < 0.1, "it stands on the bar, {raised}");
    }

    #[test]
    fn a_second_language_is_at_the_top_until_it_is_moved() {
        let mut placing = placing("subrip", "subrip", Spots::default());
        let plan = placing.plan();
        assert_eq!(drawn(&plan), [(8, 640.0, 34.0, "Two\\Nlines".into())]);
        assert_eq!(plan.shows, [true, false]);
        placing.room.top = 90.0;
        assert_eq!(drawn(&placing.plan())[0].2, 90.0, "the title is not on it");
    }

    #[test]
    fn two_languages_stand_on_each_other() {
        let spots = |second| Spots { first: None, second };
        let below = placing("subrip", "subrip", spots(Second::Below)).plan();
        assert_eq!(drawn(&below), [(2, 640.0, 686.0, "{\\i1}One{\\i0}{\\r}\\NTwo\\Nlines".into())]);
        assert_eq!(below.shows, [false, false]);
        let above = placing("subrip", "subrip", spots(Second::Above)).plan();
        assert_eq!(drawn(&above)[0].3, "Two\\Nlines{\\r}\\N{\\i1}One{\\i0}");
    }

    #[test]
    fn styled_ones_make_room_for_a_second_language_below() {
        let mut placing = placing("ass", "ass", Spots { first: None, second: Second::Below });
        let head = "PlayResY: 720\nFormat: Name, Fontname, Fontsize, Alignment, MarginV\n\
            Style: Signs,Arial,90,8,10\nStyle: Default,Arial,48,2,36";
        placing.hear("property-change", Some("sub-ass-extradata"), &text(head));
        let plan = placing.plan();
        let edge = HIGH - 36.0 - 2.0 * LINE;
        assert_eq!(drawn(&plan), [(8, 640.0, edge, "Two\\Nlines".into())]);
        assert!((plan.pos[0] / 100.0 * (HIGH - 36.0) - edge).abs() < 0.1, "{:?}", plan.pos);
        assert_eq!(plan.shows, [true, false]);
        placing.hear("property-change", Some("secondary-sub-text"), &text("Two"));
        assert_eq!(placing.plan().pos, plan.pos, "the first one stands still");
    }

    #[test]
    fn songs_and_signs_are_not_what_is_said() {
        let mut placing = placing("ass", "", Spots::default());
        let head = "Format: Name, Fontsize, Alignment, MarginV\nStyle: Song,90,8,10\nStyle: Main,48,2,36";
        placing.hear("property-change", Some("sub-ass-extradata"), &text(head));
        let events = "Dialogue: 0,0:00:01.00,0:00:02.00,Main,,0,0,0,,Hello, {\\i1}you{\\i0}\n\
            Dialogue: 0,0:00:01.00,0:00:02.00,Song,,0,0,0,,La la\n\
            Dialogue: 0,0:00:01.00,0:00:02.00,Main,,0,0,0,,{\\pos(1,2)}Shop\n\
            Dialogue: 0,0:00:01.00,0:00:02.00,Main,,0,0,0,,{\\an8}Above";
        placing.hear("property-change", Some("sub-text/ass-full"), &text(events));
        assert_eq!(placing.words()[0], ["Hello, you"]);
    }

    #[test]
    fn a_place_belongs_to_the_picture_and_stays_in_the_window() {
        let spot = Spot { side: Side::Left, x: 0.05, y: 1.08, hangs: false };
        let mut placing = placing("subrip", "", Spots { first: Some(spot), second: Second::Top });
        // A wide film with bars.
        let wide = json!({ "w": 1920, "h": 1080, "ml": 0, "mr": 0, "mt": 138, "mb": 138 });
        placing.hear("property-change", Some("osd-dimensions"), &IpcData::Json(wide));
        let (corner, x, y, _) = drawn(&placing.plan()).remove(0);
        assert_eq!((corner, x), (1, 64.0));
        assert!((y - (92.0 + 1.08 * 536.0)).abs() < 0.1, "{y}");
        let full = json!({ "w": 1920, "h": 1080, "ml": 0, "mr": 0, "mt": 0, "mb": 0 });
        placing.hear("property-change", Some("osd-dimensions"), &IpcData::Json(full));
        assert_eq!(drawn(&placing.plan())[0].2, HIGH - EDGE);
        let back = placing.view.spot(Side::Left, 64.0, 360.0, true);
        assert_eq!(placing.view.at(back), [64.0, 360.0]);
    }

    #[test]
    fn words_stay_in_the_window_at_its_side() {
        let spot = Spot { side: Side::Middle, x: 0.02, y: 0.5, hangs: true };
        let mut placing = placing("subrip", "", Spots { first: Some(spot), second: Second::Top });
        placing.hear("property-change", Some("sub-text/ass"), &text("A line of so many words"));
        assert!(drawn(&placing.plan())[0].1 > 150.0);
    }

    #[test]
    fn mpv_only_hears_what_is_new() {
        let mut placing = placing("subrip", "subrip", Spots::default());
        assert_eq!(placing.orders().len(), 5);
        assert!(placing.orders().is_empty());
        placing.hides = true;
        let orders = placing.orders();
        assert_eq!(orders.len(), 2, "{orders:?}");
        assert_eq!(orders[0]["format"], "none");
        assert_eq!(orders[1], json!(["set_property", "sub-visibility", false]));
    }

    #[test]
    fn older_ones_only_tell_the_words() {
        let mut placing = placing("subrip", "", Spots { first: None, second: Second::Top });
        assert!(!placing.hear("property-change", Some("sub-text"), &text("One")), "it knows better");
        assert_eq!(placing.texts[0], "{\\i1}One{\\i0}");
        placing.tells_style = false;
        placing.hear("property-change", Some("sub-text"), &text("{One}\nmore"));
        assert_eq!(placing.words()[0], ["{One}", "more"]);
    }

    #[test]
    fn words_are_no_orders() {
        assert_eq!(escaped("{\\an8} a\nb"), "\\{\\\u{2060}an8\\} a\\Nb");
        assert_eq!(lines("{\\i1}One{\\i0}\\NTwo\n\n"), ["One", "Two"]);
    }
}
