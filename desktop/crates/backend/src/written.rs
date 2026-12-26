//! Which subtitles a film begins with.

use crate::languages::is_same;
use crate::player::{Track, TrackKind};

/// What somebody wants to read.
#[derive(Clone, Copy, Debug)]
pub struct Wishes<'a> {
    /// The languages they read. The second one does if there is nothing in the first, and may be empty.
    pub languages: [&'a str; 2],
    /// Nothing is written while they understand what is said, except for what is foreign in it.
    pub only_foreign: bool,
    /// Rather those that don't say what can be heard.
    pub hides_sounds: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// A track of the film, by its number.
    Track(i64),
    /// The one with this place among those of the add-ons.
    Offered(usize),
    Nothing,
}

/// The one to begin with. `offered` are the languages of what add-ons have. `None` if nothing is as wanted, so that it
/// stays as the film has it.
pub fn choose(tracks: &[Track], offered: &[&str], wishes: Wishes) -> Option<Choice> {
    let speaks = |track: &Track, own: &str| track.language.as_deref().is_some_and(|code| is_same(code, own));
    let of = |kind: TrackKind, own: &str| -> Vec<&Track> {
        tracks.iter().filter(|track| track.kind == kind && speaks(track, own)).collect()
    };
    let first = |tracks: Vec<&Track>| {
        // mpv knows best which of several is the usual one.
        let own = tracks.iter().find(|track| track.is_on).or(tracks.first())?;
        Some(Choice::Track(own.id))
    };
    let languages = || wishes.languages.into_iter().filter(|own| !own.is_empty());
    let forced = |own: &str| first(of(TrackKind::Subtitles, own).into_iter().filter(|track| track.is_forced).collect());
    let is_spoken = |own: &str| of(TrackKind::Sound, own).iter().any(|track| track.is_on);
    if wishes.only_foreign && is_spoken(wishes.languages[0]) {
        return Some(forced(wishes.languages[0]).unwrap_or(Choice::Nothing));
    }
    let whole = languages().filter(|own| !(wishes.only_foreign && is_spoken(own))).find_map(|own| {
        let mut all: Vec<_> = of(TrackKind::Subtitles, own).into_iter().filter(|track| !track.is_forced).collect();
        if wishes.hides_sounds && all.iter().any(|track| !track.tells_sounds) {
            all.retain(|track| !track.tells_sounds);
        }
        first(all).or_else(|| offered.iter().position(|code| is_same(code, own)).map(Choice::Offered))
    });
    whole.or_else(|| languages().find_map(forced))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: i64, kind: TrackKind, language: &str) -> Track {
        Track {
            id,
            kind,
            language: Some(language.into()),
            name: String::new(),
            about: None,
            is_on: false,
            is_second: false,
            channels: None,
            is_added: false,
            is_forced: false,
            tells_sounds: false,
            number: None,
            codec: None,
            is_default: false,
            is_aside: false,
        }
    }

    fn written(id: i64, language: &str) -> Track {
        track(id, TrackKind::Subtitles, language)
    }

    fn spoken(language: &str) -> Track {
        Track { is_on: true, ..track(1, TrackKind::Sound, language) }
    }

    const BOTH: Wishes = Wishes { languages: ["nl", "en"], only_foreign: false, hides_sounds: false };

    #[test]
    fn the_first_language_goes_before_the_other_one_wherever_it_is() {
        let film = [spoken("jpn"), written(1, "eng"), written(2, "dut")];
        assert_eq!(choose(&film, &["nl"], BOTH), Some(Choice::Track(2)));
        assert_eq!(choose(&film[..2], &["ger", "dut"], BOTH), Some(Choice::Offered(1)));
        assert_eq!(choose(&film[..2], &["ger"], BOTH), Some(Choice::Track(1)));
        assert_eq!(choose(&film[..1], &["ger", "eng"], BOTH), Some(Choice::Offered(1)));
        assert_eq!(choose(&film[..1], &["ger"], BOTH), None);
        assert_eq!(choose(&film[..2], &[], Wishes { languages: ["nl", ""], ..BOTH }), None);
    }

    #[test]
    fn signs_alone_are_not_enough_unless_nothing_else_is_there() {
        let signs = Track { is_forced: true, is_on: true, ..written(1, "dut") };
        assert_eq!(choose(&[spoken("jpn"), signs.clone()], &["dut"], BOTH), Some(Choice::Offered(0)));
        assert_eq!(choose(&[spoken("jpn"), signs.clone(), written(2, "dut")], &[], BOTH), Some(Choice::Track(2)));
        assert_eq!(choose(&[spoken("jpn"), signs], &[], BOTH), Some(Choice::Track(1)));
    }

    #[test]
    fn who_understands_the_film_only_reads_what_is_foreign_in_it() {
        let wishes = Wishes { only_foreign: true, ..BOTH };
        let signs = Track { is_forced: true, ..written(2, "dut") };
        assert_eq!(choose(&[spoken("dut"), written(1, "dut")], &["dut"], wishes), Some(Choice::Nothing));
        assert_eq!(choose(&[spoken("dut"), written(1, "dut"), signs], &["dut"], wishes), Some(Choice::Track(2)));
        assert_eq!(choose(&[spoken("eng"), written(1, "dut")], &[], wishes), Some(Choice::Track(1)));
        assert_eq!(choose(&[spoken("eng"), written(1, "eng")], &["eng"], wishes), None, "they understand that too");
    }

    #[test]
    fn those_that_say_what_is_heard_come_last_if_nobody_wants_that() {
        let loud = Track { tells_sounds: true, is_on: true, ..written(1, "dut") };
        let film = [loud, written(2, "dut")];
        assert_eq!(choose(&film, &[], BOTH), Some(Choice::Track(1)));
        let wishes = Wishes { hides_sounds: true, ..BOTH };
        assert_eq!(choose(&film, &[], wishes), Some(Choice::Track(2)));
        assert_eq!(choose(&film[..1], &["dut"], wishes), Some(Choice::Track(1)));
    }
}
