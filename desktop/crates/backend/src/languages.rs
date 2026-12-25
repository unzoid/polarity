//! Languages of sound and subtitles, by the codes files and add-ons use.

use crate::backend::Settings;
use crate::say;
use crate::words::t;
pub use polar_app::playback::{lang_matches as is_same, normalize_language};

const SAME: &str = "same";

/// Whether anime is told apart from other titles, and so has to be known.
pub fn tells_anime(settings: &Settings) -> bool {
    settings.anime_audio_language != SAME || settings.anime_subtitle_language != SAME
}

/// The settings with the languages somebody wants for a title. Those for anime may be others.
pub fn suited(settings: Settings, is_anime: bool) -> Settings {
    if !is_anime {
        return settings;
    }
    let own = |anime: &str, others: &str| match anime {
        SAME => others.to_owned(),
        "original" => "ja".to_owned(),
        anime => anime.to_owned(),
    };
    Settings {
        audio_language: own(&settings.anime_audio_language, &settings.audio_language),
        subtitle_language: own(&settings.anime_subtitle_language, &settings.subtitle_language),
        ..settings
    }
}

/// Those that can be preferred.
// In every language.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("ar", "Arabic"),
    ("bg", "Bulgarian"),
    ("zh", "Chinese"),
    ("hr", "Croatian"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("de", "German"),
    ("el", "Greek"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hu", "Hungarian"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("no", "Norwegian"),
    ("fa", "Persian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sr", "Serbian"),
    ("sk", "Slovak"),
    ("es", "Spanish"),
    ("sv", "Swedish"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("vi", "Vietnamese"),
];

/// What a code such as `eng` or `pt-BR` stands for. One that is not known stays as it is.
pub fn name_of(code: &str) -> String {
    let short = normalize_language(code);
    let known = LANGUAGES.iter().find(|(known, _)| *known == short || short.split('-').next() == Some(*known));
    match known {
        Some((_, name)) if short.eq_ignore_ascii_case("pt-br") => say!("{name} (Brazil)"; name = t(name)),
        Some((_, name)) => t(name).to_owned(),
        None => code.to_uppercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anime_has_languages_of_its_own() {
        let settings = Settings { audio_language: "en".into(), subtitle_language: "nl".into(), ..Settings::default() };
        assert!(!tells_anime(&settings));
        let of = |settings: &Settings, is_anime| {
            let suited = suited(settings.clone(), is_anime);
            (suited.audio_language, suited.subtitle_language)
        };
        assert_eq!(of(&settings, true), ("en".into(), "nl".into()));
        let settings =
            Settings { anime_audio_language: "original".into(), anime_subtitle_language: "en".into(), ..settings };
        assert!(tells_anime(&settings));
        assert_eq!(of(&settings, false), ("en".into(), "nl".into()));
        assert_eq!(of(&settings, true), ("ja".into(), "en".into()));
    }

    #[test]
    fn long_and_short_codes_have_the_same_name() {
        assert_eq!(
            (name_of("eng"), name_of("en"), name_of("en-US")),
            ("English".into(), "English".into(), "English".into())
        );
        assert_eq!((name_of("dut"), name_of("nld"), name_of("ger")), ("Dutch".into(), "Dutch".into(), "German".into()));
        assert_eq!(name_of("qaa"), "QAA");
    }
}
