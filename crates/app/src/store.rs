//! Everything the user owns — settings, installed addons, and one space
//! (library, watch progress, anime links; see `polar_library`) per profile —
//! in one JSON file in the app data dir. API keys and add-on links go into
//! the system's keychain instead where there is one (`polar_library::vault`).

use std::collections::HashMap;
use std::path::PathBuf;

use polar_addon::Manifest;
use polar_library::opened::{self, Opened};
use polar_library::vault::{self, Secrets};
pub use polar_library::{LibraryItem, Progress, Space};
use serde::{Deserialize, Serialize};

/// Add-ons bundled with the app (public subtitle add-on only; never stream sources).
pub const BUNDLED_ADDONS: &[&str] = &["https://opensubtitles-v3.strem.io/manifest.json"];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub tmdb_key: Option<String>,
    pub tmdb_enabled: bool,
    pub tmdb_anime_catalogs: bool,
    pub tmdb_modules: polar_index::TmdbModules,
    /// TMDB metadata language & regional age-certification locale (e.g. `"en-US"`).
    pub language: String,
    /// UI interface language (BCP 47 code, e.g. `"ar"`, `"pt-BR"`, `"zh-Hans"`); empty = follow OS locale.
    pub display_language: String,
    pub autoplay_next: bool,
    pub seekr_key: Option<String>,
    pub seek_previews: bool,
    pub auto_skip: bool,
    pub audio_language: String,
    pub subtitle_language: String,
    pub anime_audio_language: String,
    pub anime_subtitle_language: String,
    pub seek_step: u32,
    pub auto_pick_source: bool,
    pub show_card_titles: bool,
    pub show_card_details: bool,
    pub show_card_ratings: bool,
    pub rating_colors: bool,
    pub episode_layout: String,
    pub ui_font: String,
    pub subtitle_style: SubtitleStyle,

    // --- Playback ---
    pub autoplay_countdown: u32,
    pub still_watching_after: u32,
    pub next_up_timing: String,
    pub auto_skip_recaps: Option<bool>,
    pub resume_playback: bool,
    pub resume_rewind: u32,
    pub watched_threshold: u32,
    pub start_fullscreen: bool,
    pub time_display: String,
    pub controls_hide_secs: u32,
    pub wheel_action: String,
    pub click_action: String,
    pub remember_speed: bool,
    pub playback_speed: f32,

    // --- Sources ---
    pub max_resolution: u32,
    pub max_movie_size_gb: f32,
    pub max_episode_size_gb: f32,
    pub hide_cam: bool,
    pub exclude_keywords: String,
    pub source_sort: String,
    pub source_auto_tags: Vec<String>,
    pub prefer_screen_resolution: bool,
    pub source_filters_hide: bool,

    // --- Services ---
    pub mdblist_key: Option<String>,
    pub omdb_key: Option<String>,
    pub ratings_enabled: bool,
    pub ratings_on_hero: bool,
    pub ratings_providers: RatingsProviders,

    // --- Subtitles ---
    pub subtitle_mode: String,

    // --- Appearance & browsing ---
    pub accent_color: String,
    pub theme: String,
    pub custom_themes: Vec<CustomTheme>,
    pub color_scheme: String,
    pub card_size: String,
    pub reduce_motion: String,
    pub hero_autoplay: bool,
    pub show_continue_watching: bool,
    pub hide_episode_thumbs: bool,
    pub hide_episode_descriptions: bool,
    pub start_page: String,
    pub trailer_autoplay: bool,
    pub trailer_sound: bool,
    pub card_rating_position: String,
    pub show_calendar: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RatingsProviders {
    pub imdb: bool,
    pub tmdb: bool,
    pub rotten_tomatoes: bool,
    pub metacritic: bool,
    pub trakt: bool,
    pub letterboxd: bool,
    pub audience: bool,
    pub mal: bool,
}

impl RatingsProviders {
    /// Returns `true` when at least one rating provider is enabled.
    pub fn any_enabled(&self) -> bool {
        self.imdb
            || self.tmdb
            || self.rotten_tomatoes
            || self.metacritic
            || self.trakt
            || self.letterboxd
            || self.audience
            || self.mal
    }
}

impl Default for RatingsProviders {
    fn default() -> Self {
        Self {
            imdb: true,
            tmdb: true,
            rotten_tomatoes: true,
            metacritic: true,
            trakt: true,
            letterboxd: true,
            audience: true,
            mal: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomTheme {
    pub id: String,
    pub name: String,
    pub accent: String,
    pub base: String,
    pub tint: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SubtitleStyle {
    pub size: u32,
    pub raise: u32,
    pub color: String,
    pub opacity: u32,
    pub outline: String,
    pub outline_color: String,
    pub background: u32,
    pub font: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_from_subtitles: Option<bool>,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            size: 100,
            raise: 0,
            color: "#FFFFFF".into(),
            opacity: 100,
            outline: "thin".into(),
            outline_color: "#000000".into(),
            background: 0,
            font: "Segoe UI Semibold".into(),
            font_from_subtitles: Some(true),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tmdb_key: None,
            tmdb_enabled: true,
            tmdb_anime_catalogs: true,
            tmdb_modules: polar_index::TmdbModules::default(),
            language: "en-US".into(),
            display_language: String::new(),
            autoplay_next: true,
            seekr_key: None,
            seek_previews: true,
            auto_skip: false,
            audio_language: String::new(),
            subtitle_language: String::new(),
            anime_audio_language: "same".into(),
            anime_subtitle_language: "same".into(),
            seek_step: 10,
            auto_pick_source: true,
            show_card_titles: false,
            show_card_details: false,
            show_card_ratings: false,
            rating_colors: false,
            episode_layout: "row".into(),
            ui_font: "polarity".into(),
            subtitle_style: SubtitleStyle::default(),
            autoplay_countdown: 8,
            still_watching_after: 0,
            next_up_timing: "credits".into(),
            auto_skip_recaps: None,
            resume_playback: true,
            resume_rewind: 0,
            watched_threshold: 92,
            start_fullscreen: false,
            time_display: "remaining".into(),
            controls_hide_secs: 2,
            wheel_action: "volume".into(),
            click_action: "toggle".into(),
            remember_speed: false,
            playback_speed: 1.0,
            max_resolution: 0,
            max_movie_size_gb: 0.0,
            max_episode_size_gb: 0.0,
            hide_cam: true,
            exclude_keywords: String::new(),
            source_sort: "best".into(),
            source_auto_tags: Vec::new(),
            prefer_screen_resolution: true,
            source_filters_hide: false,
            mdblist_key: None,
            omdb_key: None,
            ratings_enabled: true,
            ratings_on_hero: false,
            ratings_providers: RatingsProviders::default(),
            subtitle_mode: "always".into(),
            accent_color: "#0A84FF".into(),
            theme: "polar".into(),
            custom_themes: Vec::new(),
            color_scheme: "dark".into(),
            card_size: "medium".into(),
            reduce_motion: "system".into(),
            hero_autoplay: true,
            show_continue_watching: true,
            hide_episode_thumbs: false,
            hide_episode_descriptions: false,
            start_page: "home".into(),
            trailer_autoplay: true,
            trailer_sound: false,
            card_rating_position: "poster".into(),
            show_calendar: false,
        }
    }
}

impl Settings {
    pub const MAX_CUSTOM_THEMES: usize = 24;
    const MAX_THEME_TEXT: usize = 48;

    pub fn bound_custom_themes(&mut self) {
        self.custom_themes.truncate(Self::MAX_CUSTOM_THEMES);
        for t in &mut self.custom_themes {
            for text in [&mut t.id, &mut t.name, &mut t.accent, &mut t.base] {
                if text.chars().count() > Self::MAX_THEME_TEXT {
                    *text = text.chars().take(Self::MAX_THEME_TEXT).collect();
                }
            }
        }
    }

    /// Watched threshold as a fraction, kept to a sensible range.
    pub fn watched_fraction(&self) -> f64 {
        (self.watched_threshold.clamp(50, 100) as f64) / 100.0
    }

    /// Source filters for one kind of title.
    pub fn stream_filter(&self, ty: &str) -> polar_addon::StreamFilter {
        let gb = if ty == "movie" { self.max_movie_size_gb } else { self.max_episode_size_gb };
        polar_addon::StreamFilter {
            max_resolution: (self.max_resolution > 0).then(|| self.max_resolution.min(u16::MAX as u32) as u16),
            max_size_bytes: (gb > 0.0).then_some((gb as f64 * 1e9) as u64),
            hide_cam: self.hide_cam,
            exclude_words: self
                .exclude_keywords
                .split(',')
                .map(|w| w.trim().to_owned())
                .filter(|w| !w.is_empty())
                .collect(),
        }
    }

    /// Builds [`polar_index::IndexConfig`] from these settings (honoring `tmdb_enabled`).
    pub fn index_config(&self) -> polar_index::IndexConfig {
        polar_index::IndexConfig {
            tmdb_key: self
                .tmdb_enabled
                .then(|| self.tmdb_key.clone().or_else(|| std::env::var("TMDB_API_KEY").ok()))
                .flatten(),
            language: Some(self.language.clone()),
            tmdb_modules: self.tmdb_modules.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledAddon {
    pub manifest_url: String,
    pub manifest: Manifest,
    #[serde(default)]
    pub disabled: bool,
}

/// The space used when nobody is signed in.
pub const LOCAL_SPACE: &str = "local";

/// Layout of `polarity.json`, bumped when a change needs old files read differently.
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Data {
    pub version: u32,
    pub settings: Settings,
    pub addons: Vec<InstalledAddon>,
    pub bundled_addons: Vec<String>,
    pub spaces: HashMap<String, Space>,
    pub active_space: String,
    pub secrets_in_keychain: bool,
    #[serde(skip_serializing)]
    library: HashMap<String, LibraryItem>,
    #[serde(skip_serializing)]
    progress: HashMap<String, Progress>,
}

impl Data {
    pub fn space(&self) -> Option<&Space> {
        self.spaces.get(&self.active_space)
    }

    pub fn space_mut(&mut self) -> &mut Space {
        self.spaces.entry(self.active_space.clone()).or_default()
    }

    /// Puts the keychain's secrets where the file left them empty.
    pub fn fill_secrets(&mut self, from: &Secrets) {
        let settings = &mut self.settings;
        for (field, key) in [
            ("tmdbKey", &mut settings.tmdb_key),
            ("seekrKey", &mut settings.seekr_key),
            ("mdblistKey", &mut settings.mdblist_key),
            ("omdbKey", &mut settings.omdb_key),
        ] {
            if key.as_deref().unwrap_or("").is_empty() {
                if let Some(stored) = from.key(field) {
                    *key = Some(stored.into());
                }
            }
        }
        let slots = vault::slots(self.addons.iter().map(|a| a.manifest.id.as_str()));
        for (addon, slot) in self.addons.iter_mut().zip(slots) {
            if addon.manifest_url.is_empty() {
                if let Some(url) = from.addon(&slot) {
                    addon.manifest_url = url.into();
                }
            }
        }
    }

    pub fn migrate(&mut self) {
        self.version = VERSION;
        if self.active_space.is_empty() {
            self.active_space = LOCAL_SPACE.into();
        }
        if !self.library.is_empty() || !self.progress.is_empty() {
            let local = self.spaces.entry(LOCAL_SPACE.into()).or_default();
            local.library.extend(std::mem::take(&mut self.library));
            local.progress.extend(std::mem::take(&mut self.progress));
        }
    }
}

pub struct Store {
    path: PathBuf,
    pub data: Data,
    problem: Option<String>,
}

impl Store {
    pub fn load(path: PathBuf) -> Self {
        let backup = |tag: &str, what: &str| {
            let dst = path.with_extension(format!("{tag}-{}.json", now()));
            match std::fs::copy(&path, &dst) {
                Ok(_) => None,
                Err(copy) => Some(format!("{} {what} and couldn't be backed up ({copy})", path.display())),
            }
        };
        let (mut data, problem) = match opened::open::<Data>(std::fs::read(&path)) {
            Opened::Data(data) if data.version > VERSION => {
                tracing::warn!("{} is from a newer version (v{}); backing up", path.display(), data.version);
                let prob = backup(&format!("v{}", data.version), "is from a newer Polarity");
                (data, prob)
            }
            Opened::Data(data) => (data, None),
            Opened::Fresh => (Data::default(), None),
            Opened::Corrupt(e) => {
                tracing::error!("{} is unreadable ({e}); backing up", path.display());
                (Data::default(), backup("corrupt", "is damaged"))
            }
            Opened::Unreadable(e) => {
                tracing::error!("can't read {} ({e}); not saving over it", path.display());
                (Data::default(), Some(format!("{} couldn't be read ({e})", path.display())))
            }
        };
        data.migrate();
        Self { path, data, problem }
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn clone_data(&self) -> Result<Data, String> {
        if let Some(problem) = &self.problem {
            return Err(format!("not saved: {problem}"));
        }
        Ok(self.data.clone())
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_themes_are_bounded() {
        let long = "x".repeat(200);
        let theme =
            CustomTheme { id: long.clone(), name: long, accent: "#5E5CE6".into(), base: "#0a0a0a".into(), tint: 3.0 };
        let mut settings = Settings { custom_themes: vec![theme; 40], ..Settings::default() };
        settings.bound_custom_themes();
        assert_eq!(settings.custom_themes.len(), Settings::MAX_CUSTOM_THEMES);
        assert_eq!(settings.custom_themes[0].name.chars().count(), 48);
        assert_eq!(settings.custom_themes[0].accent, "#5E5CE6");
    }

    #[test]
    fn files_from_before_themes_read() {
        let settings: Settings = serde_json::from_str(r##"{"theme":"black","accentColor":"#FF375F"}"##).unwrap();
        assert_eq!(settings.theme, "black");
        assert!(settings.custom_themes.is_empty());
        assert_eq!(settings.display_language, "");
    }

    #[test]
    fn display_language_defaults_empty_and_stays_separate_from_tmdb_language() {
        let defaults = Settings::default();
        assert_eq!(defaults.display_language, "");
        assert_eq!(defaults.language, "en-US");

        let json = serde_json::to_value(&defaults).unwrap();
        assert_eq!(json.get("displayLanguage").and_then(|v| v.as_str()), Some(""));
        assert_eq!(json.get("language").and_then(|v| v.as_str()), Some("en-US"));

        let parsed: Settings = serde_json::from_str(r#"{"displayLanguage":"ar","language":"fr-FR"}"#).unwrap();
        assert_eq!(parsed.display_language, "ar");
        assert_eq!(parsed.language, "fr-FR");
        assert_eq!(parsed.index_config().language.as_deref(), Some("fr-FR"));

        let only_ui: Settings = serde_json::from_str(r#"{"displayLanguage":"pt-BR"}"#).unwrap();
        assert_eq!(only_ui.display_language, "pt-BR");
        assert_eq!(only_ui.language, "en-US");
        assert_eq!(only_ui.index_config().language.as_deref(), Some("en-US"));
    }
}
