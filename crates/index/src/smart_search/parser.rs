//! Compositional query parser for Smart Search v2:
//! - Wires all 64 `TONE_AXES` (single words + multi-word idioms)
//! - Scope-aware negation (`not too scary`, `without any violence`) + open-vocab negation spans
//! - Setting-vs-release temporal grammar (`about 1969` vs `after 2018` / `90s` / `2010-2020`)
//! - Compound media constraints (`anime movie`, `anime series`, `movie`, `series`)
//! - Runtime bounds (`under 100m`, `over 2h`, `short`, `long`)
//! - Relational `"like X [but Y]"` pivot extraction
//! - Respects `exclude_signals` from `SmartSearchRequest`

use std::collections::HashSet;

use super::text::fold_latin_to_ascii;
use super::{SmartSignal, CANONICAL_GENRES, TONE_AXES};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaConstraint {
    Movie,
    Series,
    Anime,
    AnimeMovie,
    AnimeSeries,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedQuery {
    pub positive_text: String,
    /// Non-filter content tokens remaining after stripping consumed year/media/runtime/country/genre/era cues
    /// (e.g. `"dune 1984"` -> `"dune"`, `"south park movie"` -> `"south park"`).
    pub unconsumed_text: String,
    /// Open-vocabulary negated text for semantic vector subtraction & BM25 negative penalty.
    pub negative_text: String,
    /// Detected `"like <anchor> [but <modifier>]"` raw anchor phrase (resolved against titles in v2).
    pub pivot_anchor_phrase: Option<String>,
    /// Hard release-year filter (ONLY when unambiguous release syntax, never setting/topic years).
    pub year_range: Option<(u16, u16)>,
    pub year_signal_id: Option<String>,
    pub year_label: Option<String>,
    /// Soft era nudges (`classic` / `recent`).
    pub want_old: bool,
    pub want_recent: bool,
    /// Hard runtime filters (softly allows unknown `runtime == 0` with small penalty).
    pub max_runtime: Option<u16>,
    pub min_runtime: Option<u16>,
    pub runtime_signal_id: Option<String>,
    pub media_filter: Option<MediaConstraint>,
    pub media_signal_id: Option<String>,
    /// Quality / rating cues.
    pub want_top: bool,
    pub want_gem: bool,
    pub min_acclaim: Option<f32>,
    /// Country boosts (`"KR"`, `"JP"`, ...).
    pub want_countries: Vec<&'static str>,
    /// Positive & negated canonical genre bitmasks.
    pub want_gmask: u32,
    pub neg_gmask: u32,
    /// Tone axis indices (`0..64`).
    pub boost_axes: Vec<usize>,
    pub anti_axes: Vec<usize>,
    pub neg_axis_groups: Vec<Vec<usize>>,
    /// True if query contains explicit filters, tones, negations, countries, or genres.
    pub has_explicit_filter: bool,
    pub has_descriptor: bool,
    /// True if query is purely filters/genres/era/country/media (for `FilterBrowse` intent).
    pub is_filter_browse: bool,
    pub signals: Vec<SmartSignal>,
}

pub fn axis_index(name: &str) -> Option<usize> {
    TONE_AXES.iter().position(|&a| a == name)
}

fn genre_bit(name: &str) -> u32 {
    CANONICAL_GENRES.iter().position(|&g| g == name).map_or(0, |i| 1u32 << i)
}

type MultiwordToneCue = (&'static str, &'static str, &'static str, &'static [&'static str], &'static [&'static str]);

/// Multi-word tone & idiom phrases matched BEFORE single-word lookup (covers all 64 axes!).
/// Returns `(signal_id_suffix, label, boost_axes, soft_anti_axes)`.
fn multiword_tone_cues() -> &'static [MultiwordToneCue] {
    &[
        ("feel good", "feel_good", "Feel-good", &["comforting", "heartwarming", "crowd_pleaser"], &["bleak", "scary"]),
        ("mind bending", "mind_bending", "Mind-bending", &["mind_bending", "psychological", "cerebral"], &[]),
        ("mind fuck", "mind_bending", "Mind-bending", &["mind_bending", "psychological"], &[]),
        ("slow burn", "slow_burn", "Slow burn", &["slow_burn"], &["fast_paced"]),
        ("fast paced", "fast_paced", "Fast-paced", &["fast_paced"], &["slow_burn"]),
        ("action packed", "fast_paced", "Action-packed", &["fast_paced", "intense_action"], &["slow_burn"]),
        ("time loop", "time_loop", "Time loop", &["time_loop", "mind_bending"], &[]),
        ("groundhog day", "time_loop", "Time loop", &["time_loop"], &[]),
        ("reliving the same day", "time_loop", "Time loop", &["time_loop"], &[]),
        ("same day over", "time_loop", "Time loop", &["time_loop"], &[]),
        ("found family", "found_family", "Found family", &["found_family", "heartwarming"], &[]),
        ("coming of age", "coming_of_age", "Coming of age", &["coming_of_age"], &[]),
        ("single location", "single_location", "Single location", &["single_location"], &[]),
        ("one room", "single_location", "Single location", &["single_location"], &[]),
        ("bottle episode", "single_location", "Single location", &["single_location"], &[]),
        ("political intrigue", "political_intrigue", "Political intrigue", &["political_intrigue"], &[]),
        ("eat the rich", "eat_the_rich", "Eat the rich", &["eat_the_rich", "satirical"], &[]),
        ("class satire", "eat_the_rich", "Eat the rich", &["eat_the_rich", "satirical"], &[]),
        (
            "unreliable narrator",
            "unreliable_narrator",
            "Unreliable narrator",
            &["unreliable_narrator", "psychological", "mind_bending"],
            &[],
        ),
        ("plot twist", "mind_bending", "Plot twist", &["mind_bending", "unreliable_narrator", "mystery_puzzle"], &[]),
        ("twist ending", "mind_bending", "Plot twist", &["mind_bending", "unreliable_narrator"], &[]),
        ("slice of life", "slice_of_life", "Slice of life", &["slice_of_life", "cozy"], &["intense_action", "gory"]),
        ("visually stunning", "visually_stunning", "Visually stunning", &["visually_stunning"], &[]),
        ("gorgeous cinematography", "visually_stunning", "Visually stunning", &["visually_stunning"], &[]),
        ("happy ending", "happy_ending", "Happy ending", &["happy_ending", "heartwarming"], &["bleak"]),
        ("space opera", "space_opera", "Space opera", &["space_opera"], &[]),
        ("true story", "true_story", "True story", &["true_story"], &[]),
        ("based on a true", "true_story", "True story", &["true_story"], &[]),
        ("real life", "true_story", "True story", &["true_story"], &[]),
        ("epic fantasy", "epic_fantasy", "Epic fantasy", &["epic_fantasy"], &[]),
        ("high fantasy", "epic_fantasy", "Epic fantasy", &["epic_fantasy"], &[]),
        ("murder mystery", "whodunit", "Whodunit", &["whodunit", "mystery_puzzle"], &[]),
        ("enemies to lovers", "enemies_to_lovers", "Enemies to lovers", &["enemies_to_lovers", "romantic"], &[]),
        ("road trip", "road_trip", "Road trip", &["road_trip"], &[]),
        ("workplace drama", "workplace_drama", "Workplace drama", &["workplace_drama"], &[]),
        ("office comedy", "workplace_drama", "Workplace", &["workplace_drama", "funny"], &[]),
        ("crime syndicate", "crime_syndicate", "Crime syndicate", &["crime_syndicate"], &[]),
        ("organized crime", "crime_syndicate", "Crime syndicate", &["crime_syndicate"], &[]),
        ("mob boss", "crime_syndicate", "Crime syndicate", &["crime_syndicate"], &[]),
        ("female led", "female_led", "Female-led", &["female_led"], &[]),
        ("strong female", "female_led", "Female-led", &["female_led"], &[]),
        (
            "family friendly",
            "family_friendly",
            "Family friendly",
            &["family_friendly", "comforting"],
            &["gory", "scary", "violent"],
        ),
        ("crowd pleaser", "crowd_pleaser", "Crowd-pleaser", &["crowd_pleaser"], &["bleak"]),
        ("historical war", "historical_war", "Historical war", &["historical_war"], &[]),
        ("world war", "historical_war", "Historical war", &["historical_war"], &[]),
        ("dark comedy", "satirical", "Dark comedy", &["satirical", "dark", "funny"], &["family_friendly"]),
        ("black comedy", "satirical", "Dark comedy", &["satirical", "dark", "funny"], &["family_friendly"]),
        ("arthouse indie", "arthouse_indie", "Arthouse", &["arthouse_indie"], &[]),
        ("film noir", "noir", "Noir", &["noir", "dark"], &["cozy"]),
        ("neo noir", "noir", "Noir", &["noir", "dark"], &["cozy"]),
        ("jump scares", "scary", "Scary", &["scary"], &["comforting", "cozy"]),
        ("martial arts", "intense_action", "Action", &["intense_action", "violent"], &["cozy"]),
    ]
}

/// Returns true if `norm` matches one of the multi-word semantic tone/idiom phrases
/// (excluding iconic movie titles like `"groundhog day"` so exact-title lookup still wins).
pub fn is_multiword_tone_phrase(norm: &str) -> bool {
    if norm == "groundhog day" {
        return false;
    }
    multiword_tone_cues().iter().any(|&(phrase, _, _, _, _)| phrase == norm)
}

/// Single-word tone cues covering every remaining axis in `TONE_AXES` (0..63).
pub fn single_tone_cue(
    word: &str,
) -> Option<(&'static str, &'static str, &'static [&'static str], &'static [&'static str])> {
    Some(match word {
        "comforting" | "comfort" | "warmer" => {
            ("comforting", "Comforting", &["comforting", "cozy", "heartwarming"], &["scary", "gory", "bleak"])
        }
        "cozy" | "cosy" | "cozier" => {
            ("cozy", "Cozy", &["cozy", "comforting", "heartwarming"], &["scary", "gory", "violent"])
        }
        "heartwarming" | "uplifting" | "happier" | "wholesomer" => {
            ("heartwarming", "Heartwarming", &["heartwarming", "comforting", "happy_ending"], &["bleak", "gory"])
        }
        "wholesome" => {
            ("wholesome", "Wholesome", &["comforting", "family_friendly", "heartwarming"], &["gory", "dark", "scary"])
        }
        "feel-good" | "feelgood" => {
            ("feel_good", "Feel-good", &["comforting", "heartwarming", "crowd_pleaser"], &["bleak", "scary"])
        }
        "funny" | "funnier" | "hilarious" | "laugh" | "humorous" | "comedic" => {
            ("funny", "Funny", &["funny"], &["bleak"])
        }
        "fun" | "entertaining" => ("fun", "Fun", &["funny", "crowd_pleaser", "fast_paced"], &["bleak", "gory"]),
        "lighthearted" | "lighter" | "breezy" | "chill" => {
            ("lighthearted", "Lighthearted", &["comforting", "funny", "cozy"], &["dark", "bleak", "scary"])
        }
        "dark" | "darker" | "brooding" => ("dark", "Dark", &["dark", "psychological"], &["cozy", "family_friendly"]),
        "bleak" | "bleaker" | "grim" | "grimmer" | "hopeless" => {
            ("bleak", "Bleak", &["bleak", "dark"], &["comforting", "cozy", "happy_ending"])
        }
        "depressing" | "devastating" => {
            ("depressing", "Depressing", &["bleak", "tearjerker"], &["comforting", "funny"])
        }
        "scary" | "scarier" | "terrifying" | "creepy" | "creepier" | "spooky" | "chilling" => {
            ("scary", "Scary", &["scary"], &["comforting", "cozy"])
        }
        "gory" | "gorier" | "gore" | "bloody" | "bloodier" | "brutal" => {
            ("gory", "Gory", &["gory", "violent"], &["family_friendly", "cozy"])
        }
        "violent" | "violence" | "fighting" => {
            ("violent", "Action-heavy", &["violent", "intense_action"], &["cozy", "family_friendly"])
        }
        "slow" | "slower" | "slow-burn" | "meditative" => ("slow_burn", "Slow burn", &["slow_burn"], &["fast_paced"]),
        "fast" | "faster" | "fast-paced" | "kinetic" | "thrilling" => {
            ("fast_paced", "Fast-paced", &["fast_paced"], &["slow_burn"])
        }
        "mind-bending" | "mindbending" | "twisty" | "trippy" | "trippier" | "surreal" => {
            ("mind_bending", "Mind-bending", &["mind_bending", "psychological"], &[])
        }
        "psychological" => ("psychological", "Psychological", &["psychological"], &[]),
        "romantic" => ("romantic", "Romantic", &["romantic"], &[]),
        "family-friendly" | "kids" | "children" => {
            ("family_friendly", "Family friendly", &["family_friendly"], &["gory", "scary", "violent"])
        }
        "sad" | "sadder" | "tearjerker" | "cry" | "heartbreaking" => {
            ("tearjerker", "Emotional", &["tearjerker", "melancholic"], &["funny"])
        }
        "emotional" | "moving" | "touching" => ("emotional", "Emotional", &["tearjerker", "heartwarming"], &[]),
        "satirical" | "satire" | "ironic" => ("satirical", "Satirical", &["satirical"], &[]),
        "whodunit" | "whodunnit" | "detective" => ("whodunit", "Whodunit", &["whodunit", "mystery_puzzle"], &[]),
        "timeloop" | "time-loop" => ("time_loop", "Time loop", &["time_loop"], &[]),
        "claustrophobic" | "trapped" => ("single_location", "Claustrophobic", &["single_location", "survival"], &[]),
        "heist" | "heists" | "robbery" | "caper" => ("heist", "Heist", &["heist"], &[]),
        "revenge" | "vengeance" => ("revenge", "Revenge", &["revenge"], &[]),
        "underdog" => ("underdog", "Underdog", &["underdog"], &[]),
        "politics" | "political" | "conspiracy" | "espionage" => {
            ("political_intrigue", "Political", &["political_intrigue"], &[])
        }
        "cyberpunk" | "steampunk" => ("cyberpunk_steampunk", "Cyberpunk", &["cyberpunk_steampunk"], &[]),
        "christmas" | "holiday" | "xmas" => ("christmas_holiday", "Holiday", &["christmas_holiday"], &[]),
        "survival" | "apocalypse" | "post-apocalyptic" => ("survival", "Survival", &["survival"], &[]),
        "absurdist" | "absurd" | "quirky" | "quirkier" | "weird" | "weirder" | "offbeat" => {
            ("absurdist", "Absurdist", &["absurdist"], &[])
        }
        "bittersweet" | "poignant" => ("bittersweet", "Bittersweet", &["bittersweet", "melancholic"], &[]),
        "cerebral" | "smart" | "smarter" | "intelligent" | "philosophical" => {
            ("cerebral", "Cerebral", &["cerebral", "mind_bending"], &[])
        }
        "isekai" => ("isekai", "Isekai", &["isekai"], &[]),
        "shonen" | "shounen" => ("shonen", "Shonen", &["shonen"], &[]),
        "seinen" => ("seinen", "Seinen", &["seinen"], &[]),
        "dystopian" | "dystopia" | "totalitarian" => ("dystopian", "Dystopian", &["dystopian"], &[]),
        "bingeable" | "binge" | "addictive" => ("bingeable", "Bingeable", &["bingeable"], &[]),
        "noir" => ("noir", "Noir", &["noir", "dark"], &["cozy"]),
        "supernatural" | "occult" | "paranormal" | "ghosts" => ("supernatural", "Supernatural", &["supernatural"], &[]),
        "monsters" | "monster" | "kaiju" | "creatures" | "alien" | "aliens" | "zombies" => {
            ("monsters_creatures", "Monsters", &["monsters_creatures"], &[])
        }
        "melancholic" | "melancholy" | "wistful" | "lonely" => ("melancholic", "Melancholic", &["melancholic"], &[]),
        "nostalgic" | "nostalgia" | "retro" => ("nostalgic", "Nostalgic", &["nostalgic"], &[]),
        "campy" | "campier" | "camp" | "cheesy" | "cheesier" | "schlock" => {
            ("campy", "Campy", &["campy"], &["gritty_realistic"])
        }
        "gritty" | "grittier" | "realistic" | "grounded" | "raw" => {
            ("gritty_realistic", "Gritty", &["gritty_realistic"], &["campy"])
        }
        "puzzle" | "riddle" | "labyrinthine" => ("mystery_puzzle", "Puzzle mystery", &["mystery_puzzle"], &[]),
        "sports" | "sport" | "boxing" | "racing" | "football" | "basketball" => {
            ("sports_competition", "Sports", &["sports_competition"], &[])
        }
        "mafia" | "mob" | "cartel" | "gangster" | "yakuza" => {
            ("crime_syndicate", "Crime syndicate", &["crime_syndicate"], &[])
        }
        "arthouse" | "indie" | "avant-garde" => ("arthouse_indie", "Arthouse", &["arthouse_indie"], &[]),
        "musical" | "music" | "band" | "jazz" | "concert" => ("music_driven", "Music-driven", &["music_driven"], &[]),
        _ => return None,
    })
}

/// Negation target word -> `(label, tone_axes_to_penalize, genre_mask_to_penalize)`.
fn neg_target(word: &str) -> Option<(&'static str, &'static [&'static str], u32)> {
    Some(match word {
        "scary" | "horror" | "scares" | "scare" | "jumpscare" | "jumpscares" | "creepy" | "spooky" | "terrifying" => {
            ("Not scary", &["scary", "gory"], genre_bit("Horror"))
        }
        "gore" | "gory" | "blood" | "bloody" | "graphic" | "torture" | "slasher" => ("No gore", &["gory"], 0),
        "violent" | "violence" | "brutal" | "brutality" => ("No violence", &["violent", "gory", "intense_action"], 0),
        "fighting" | "fights" | "fight" | "combat" | "battles" | "battle" | "shootouts" => {
            ("No fighting", &["violent", "intense_action", "shonen"], 0)
        }
        "action" | "explosions" => ("No heavy action", &["intense_action", "violent"], genre_bit("Action")),
        "depressing" | "devastating" | "tragic" | "tragedy" => ("Not depressing", &["bleak", "dark", "tearjerker"], 0),
        "sad" | "tearjerker" | "crying" | "melancholic" => ("Not sad", &["bleak", "tearjerker", "melancholic"], 0),
        "bleak" | "grim" | "hopeless" => ("Not bleak", &["bleak", "dark"], 0),
        "dark" => ("Not dark", &["dark", "bleak", "scary"], 0),
        "romance" | "romantic" | "love" => ("No romance", &["romantic", "enemies_to_lovers"], genre_bit("Romance")),
        "slow" | "boring" => ("Not slow", &["slow_burn"], 0),
        "funny" | "comedy" | "silly" | "cheesy" | "campy" | "corny" | "crude" | "vulgar" | "raunchy" => {
            ("Not silly/crude", &["campy"], 0)
        }
        "supernatural" | "magic" | "fantasy" | "ghosts" => {
            ("No supernatural", &["supernatural", "epic_fantasy"], genre_bit("Fantasy"))
        }
        "monsters" | "aliens" | "zombies" | "creatures" => ("No monsters/aliens", &["monsters_creatures"], 0),
        "politics" | "political" => ("No politics", &["political_intrigue"], 0),
        "kids" | "childish" => ("Not for kids", &["family_friendly"], genre_bit("Family")),
        "musical" | "singing" => ("No musical", &["music_driven"], genre_bit("Music")),
        "war" | "warfare" => ("No war", &["historical_war"], genre_bit("War")),
        _ => return None,
    })
}

fn is_neg_modifier(tok: &str) -> bool {
    matches!(
        tok,
        "too"
            | "very"
            | "super"
            | "overly"
            | "really"
            | "any"
            | "much"
            | "heavy"
            | "intense"
            | "extreme"
            | "excessive"
            | "gratuitous"
            | "mindless"
            | "nonstop"
            | "constant"
            | "cheap"
            | "loud"
            | "over"
            | "the"
            | "top"
            | "over-the-top"
            | "a"
            | "lot"
            | "of"
            | "jump"
            | "space"
            | "gun"
            | "martial"
    )
}

pub fn country_cue(word: &str) -> Option<(&'static str, &'static str)> {
    Some(match word {
        "korean" | "kdrama" | "k-drama" => ("KR", "Korean"),
        "japanese" | "japan" => ("JP", "Japanese"),
        "french" | "france" => ("FR", "French"),
        "british" | "uk" | "english" => ("GB", "British"),
        "german" | "germany" => ("DE", "German"),
        "spanish" | "spain" => ("ES", "Spanish"),
        "italian" | "italy" => ("IT", "Italian"),
        "brazilian" | "brazil" => ("BR", "Brazilian"),
        "indian" | "bollywood" | "india" => ("IN", "Indian"),
        "australian" | "aussie" => ("AU", "Australian"),
        "canadian" => ("CA", "Canadian"),
        "mexican" | "mexico" => ("MX", "Mexican"),
        "swedish" | "sweden" => ("SE", "Swedish"),
        "danish" | "denmark" => ("DK", "Danish"),
        "norwegian" | "norway" => ("NO", "Norwegian"),
        "irish" | "ireland" => ("IE", "Irish"),
        "chinese" | "china" => ("CN", "Chinese"),
        "taiwanese" | "taiwan" => ("TW", "Taiwanese"),
        "iranian" | "iran" => ("IR", "Iranian"),
        "thai" | "thailand" => ("TH", "Thai"),
        "polish" | "poland" => ("PL", "Polish"),
        "turkish" | "turkey" => ("TR", "Turkish"),
        "russian" | "soviet" => ("RU", "Russian"),
        "argentine" | "argentinian" => ("AR", "Argentinian"),
        _ => return None,
    })
}

pub fn genre_cue_mask(word: &str) -> u32 {
    match word {
        "action" => genre_bit("Action"),
        "adventure" => genre_bit("Adventure"),
        "animation" | "animated" => genre_bit("Animation"),
        "comedy" | "comedies" | "sitcom" => genre_bit("Comedy"),
        "crime" | "noir" => genre_bit("Crime"),
        "documentary" | "documentaries" | "doc" | "docs" => genre_bit("Documentary"),
        "drama" | "dramas" => genre_bit("Drama"),
        "family" => genre_bit("Family"),
        "fantasy" => genre_bit("Fantasy"),
        "history" | "historical" => genre_bit("History"),
        "horror" | "slasher" => genre_bit("Horror"),
        "music" | "musical" | "musicals" => genre_bit("Music"),
        "mystery" | "mysteries" | "whodunit" => genre_bit("Mystery"),
        "romance" | "romantic" => genre_bit("Romance"),
        "romcom" | "romcoms" | "rom-com" | "rom-coms" => genre_bit("Romance") | genre_bit("Comedy"),
        "sci-fi" | "scifi" | "cyberpunk" => genre_bit("Sci-Fi"),
        "thriller" | "thrillers" | "suspense" => genre_bit("Thriller"),
        "war" => genre_bit("War"),
        "western" | "westerns" => genre_bit("Western"),
        _ => 0,
    }
}

fn genre_label(word: &str) -> Option<&'static str> {
    Some(match word {
        "action" => "Action",
        "adventure" => "Adventure",
        "animation" | "animated" => "Animation",
        "comedy" | "comedies" | "sitcom" => "Comedy",
        "crime" => "Crime",
        "documentary" | "documentaries" | "doc" | "docs" => "Documentary",
        "drama" | "dramas" => "Drama",
        "family" => "Family",
        "fantasy" => "Fantasy",
        "history" | "historical" => "History",
        "horror" | "slasher" => "Horror",
        "music" | "musical" | "musicals" => "Music",
        "mystery" | "mysteries" => "Mystery",
        "romance" => "Romance",
        "romcom" | "romcoms" | "rom-com" | "rom-coms" => "Rom-Com",
        "sci-fi" | "scifi" => "Sci-Fi",
        "thriller" | "thrillers" | "suspense" => "Thriller",
        "war" => "War",
        "western" | "westerns" => "Western",
        _ => return None,
    })
}

pub fn parse_decade(tok: &str) -> Option<(u16, u16)> {
    let clean = tok.trim_matches(|c| c == '\'' || c == '’' || c == ',');
    let body = clean.strip_suffix('s').or_else(|| clean.strip_suffix("'s")).or_else(|| clean.strip_suffix("’s"))?;
    if body.len() == 4 {
        let y: u16 = body.parse().ok()?;
        if (1920..=2020).contains(&y) && y.is_multiple_of(10) {
            return Some((y, y + 9));
        }
    } else if body.len() == 2 {
        let d: u16 = body.parse().ok()?;
        if (20..=90).contains(&d) && d.is_multiple_of(10) {
            return Some((1900 + d, 1900 + d + 9));
        }
        if d == 0 || d == 10 {
            return Some((2000 + d, 2000 + d + 9));
        }
    }
    None
}

pub fn parse_year(tok: &str) -> Option<u16> {
    let clean = tok.trim_matches(|c: char| !c.is_ascii_digit());
    if clean.len() == 4 {
        let y: u16 = clean.parse().ok()?;
        if (1920..=2029).contains(&y) {
            return Some(y);
        }
    }
    None
}

fn parse_rating_cue(tok: &str) -> Option<f32> {
    let body = tok.strip_suffix('+')?;
    let val: f32 = body.parse().ok()?;
    if (5.0..=9.5).contains(&val) {
        return Some((val / 10.0).clamp(0.5, 0.95));
    }
    None
}

fn is_setting_preposition(tokens: &[&str], idx: usize) -> bool {
    if idx == 0 {
        return false;
    }
    let prev = tokens[idx - 1];
    if matches!(prev, "about" | "during" | "circa") {
        return true;
    }
    if idx >= 2
        && matches!(tokens[idx - 2], "set" | "takes" | "taking" | "about")
        && matches!(prev, "in" | "during" | "the")
    {
        return true;
    }
    if idx >= 3 && tokens[idx - 3] == "set" && tokens[idx - 2] == "in" && prev == "the" {
        return true;
    }
    // In descriptive/plot queries ("group of kids in the 1980s...", "chess prodigy in the 1960s..."),
    // "in the <decade>" or "in <year>" is a setting unless preceded by "released"/"made"/"filmed".
    if tokens.len() >= 5 && idx >= 2 && tokens[idx - 2] == "in" && prev == "the" {
        let is_release_verb = idx >= 3 && matches!(tokens[idx - 3], "released" | "made" | "filmed" | "produced");
        if !is_release_verb {
            return true;
        }
    }
    if tokens.len() >= 6 && prev == "in" {
        let is_release_verb = idx >= 2 && matches!(tokens[idx - 2], "released" | "made" | "filmed" | "produced");
        if !is_release_verb {
            return true;
        }
    }
    // Check if followed by a historical event word (e.g., "1969 moon landing", "1945 war")
    if let Some(&nxt) = tokens.get(idx + 1) {
        if matches!(nxt, "moon" | "war" | "landing" | "revolution" | "crisis" | "uprising" | "election" | "olympics") {
            return true;
        }
    }
    false
}

/// Detects relational `"like <X> [but/with/without <Y>]"` pivot queries.
/// Returns `(anchor_phrase, modifier_text)` when detected, preserving any leading media type
/// (`"movies like inception"` -> `("inception", "movies")`).
fn extract_pivot_phrase(folded: &str) -> Option<(String, String)> {
    let markers: &[(&str, Option<&str>)] = &[
        ("anime movies like ", Some("anime movies")),
        ("anime movie like ", Some("anime movie")),
        ("anime series like ", Some("anime series")),
        ("anime shows like ", Some("anime shows")),
        ("similar to ", None),
        ("movies like ", Some("movies")),
        ("movie like ", Some("movie")),
        ("films like ", Some("films")),
        ("film like ", Some("film")),
        ("shows like ", Some("shows")),
        ("show like ", Some("show")),
        ("series like ", Some("series")),
        ("anime like ", Some("anime")),
        ("vibe of ", None),
        ("feels like ", None),
        ("like ", None),
    ];
    let mut best: Option<(usize, usize, Option<&str>)> = None;
    for &(m, preserved_media) in markers {
        if let Some(pos) = folded.find(m) {
            let valid_start = pos == 0 || folded.as_bytes()[pos - 1].is_ascii_whitespace();
            if valid_start {
                let start = pos + m.len();
                // Prefer earliest start; on ties prefer longest marker (e.g. "movies like " over "like ")
                let better = match best {
                    None => true,
                    Some((bp, bs, _)) => pos < bp || (pos == bp && start > bs),
                };
                if better {
                    best = Some((pos, start, preserved_media));
                }
            }
        }
    }
    let (marker_pos, after_marker, preserved_media) = best?;
    let prefix = folded[..marker_pos].trim();
    let rest = folded[after_marker..].trim();
    if rest.is_empty() {
        return None;
    }
    // Split anchor from modifier at conjunctions/prepositions
    let splitters = [
        " but ",
        " except ",
        " without ",
        " with ",
        " that ",
        " where ",
        " set in ",
        " in the ",
        " from the ",
        " under ",
        " not ",
    ];
    let mut split_at = rest.len();
    let mut mod_start = rest.len();
    for sp in splitters {
        if let Some(p) = rest.find(sp) {
            if p >= 2 && p < split_at {
                split_at = p;
                // Keep "without"/"not"/"under" inside modifier so negation/runtime still fires!
                mod_start = if matches!(sp, " without " | " not " | " under ") { p + 1 } else { p + sp.len() };
            }
        }
    }
    let anchor =
        rest[..split_at].trim().trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ' ' && c != '-' && c != '\'');
    if anchor.len() < 2 || anchor.split_whitespace().count() > 7 {
        return None;
    }
    // Reject generic non-title anchors like "like a dream", "like me"
    if matches!(anchor, "a" | "an" | "the" | "this" | "that" | "me" | "it") {
        return None;
    }
    let mut modifier = String::new();
    if !prefix.is_empty() {
        modifier.push_str(prefix);
    }
    if let Some(media) = preserved_media {
        if !modifier.is_empty() {
            modifier.push(' ');
        }
        modifier.push_str(media);
    }
    let tail = rest[mod_start..].trim();
    if !tail.is_empty() {
        if !modifier.is_empty() {
            modifier.push(' ');
        }
        modifier.push_str(tail);
    }
    Some((anchor.to_string(), modifier))
}

/// Parses a user query into structured filters, tone boosts, negations, pivot anchor, and UI signals.
pub fn parse_query(raw: &str, exclude_signals: &[String]) -> ParsedQuery {
    let excluded: HashSet<&str> = exclude_signals.iter().map(String::as_str).collect();
    let folded = fold_latin_to_ascii(raw.trim());
    let mut pq = ParsedQuery::default();

    // Check for "like <X> [but <Y>]" pivot syntax (unless pivot dismissed)
    let work_text = if !excluded.iter().any(|s| s.starts_with("pivot:")) {
        if let Some((anchor, modifier)) = extract_pivot_phrase(&folded) {
            pq.pivot_anchor_phrase = Some(anchor);
            modifier
        } else {
            folded.clone()
        }
    } else {
        folded.clone()
    };

    let tokens: Vec<&str> = work_text.split_whitespace().collect();
    let mut skip_pos = vec![false; tokens.len()];
    let mut filter_consumed = vec![false; tokens.len()];
    // Explicit release-year/range tokens (NOT decades like "90s", which help dense vibe matching)
    // are stripped from `positive_text` so `"dune 1984"` never polls George Orwell's *1984*!
    let mut strip_from_positive = vec![false; tokens.len()];

    let push_sig = |signals: &mut Vec<SmartSignal>, id: String, kind: &str, label: String, hard_filter: bool| {
        if !signals.iter().any(|s| s.id == id) {
            signals.push(SmartSignal { id, kind: kind.into(), label, removable: true, hard_filter });
        }
    };

    // 1. Temporal parser: ranges ("2010-2020", "between 2010 and 2020"), "after 2018", "before 2000", decades, release years
    let mut i = 0usize;
    while i < tokens.len() {
        let t = tokens[i];
        // Hyphen range "2010-2020"
        if let Some((a, b)) = t.split_once('-') {
            if let (Some(y1), Some(y2)) = (parse_year(a), parse_year(b)) {
                if y1 <= y2 {
                    let sig_id = format!("era:{y1}-{y2}");
                    if !excluded.contains(sig_id.as_str()) {
                        pq.year_range = Some((y1, y2));
                        pq.year_signal_id = Some(sig_id.clone());
                        pq.year_label = Some(format!("{y1}–{y2}"));
                        push_sig(&mut pq.signals, sig_id, "era", format!("{y1}–{y2}"), true);
                        filter_consumed[i] = true;
                        strip_from_positive[i] = true;
                        break;
                    }
                }
            }
        }
        // "after 2018" / "since 2018"
        if matches!(t, "after" | "since") {
            if let Some(y) = tokens.get(i + 1).and_then(|s| parse_year(s)) {
                let sig_id = format!("era:after-{y}");
                if !excluded.contains(sig_id.as_str()) {
                    pq.year_range = Some((y, 2030));
                    pq.year_signal_id = Some(sig_id.clone());
                    pq.year_label = Some(format!("{y}+"));
                    push_sig(&mut pq.signals, sig_id, "era", format!("{y}+"), true);
                    filter_consumed[i] = true;
                    filter_consumed[i + 1] = true;
                    strip_from_positive[i] = true;
                    strip_from_positive[i + 1] = true;
                    break;
                }
            }
        }
        // "before 2000"
        if t == "before" {
            if let Some(y) = tokens.get(i + 1).and_then(|s| parse_year(s)) {
                let sig_id = format!("era:before-{y}");
                if !excluded.contains(sig_id.as_str()) {
                    pq.year_range = Some((1900, y.saturating_sub(1)));
                    pq.year_signal_id = Some(sig_id.clone());
                    pq.year_label = Some(format!("Before {y}"));
                    push_sig(&mut pq.signals, sig_id, "era", format!("Before {y}"), true);
                    filter_consumed[i] = true;
                    filter_consumed[i + 1] = true;
                    strip_from_positive[i] = true;
                    strip_from_positive[i + 1] = true;
                    break;
                }
            }
        }
        // "2010 to 2020"
        if let Some(y1) = parse_year(t) {
            if tokens.get(i + 1).is_some_and(|&w| w == "to" || w == "and") {
                if let Some(y2) = tokens.get(i + 2).and_then(|s| parse_year(s)) {
                    if y1 <= y2 {
                        let sig_id = format!("era:{y1}-{y2}");
                        if !excluded.contains(sig_id.as_str()) {
                            pq.year_range = Some((y1, y2));
                            pq.year_signal_id = Some(sig_id.clone());
                            pq.year_label = Some(format!("{y1}–{y2}"));
                            push_sig(&mut pq.signals, sig_id, "era", format!("{y1}–{y2}"), true);
                            filter_consumed[i] = true;
                            filter_consumed[i + 1] = true;
                            filter_consumed[i + 2] = true;
                            strip_from_positive[i] = true;
                            strip_from_positive[i + 1] = true;
                            strip_from_positive[i + 2] = true;
                            break;
                        }
                    }
                }
            }
        }
        // Decade ("90s", "1990s") unless setting preposition ("set in the 1980s")
        if let Some(dec) = parse_decade(t) {
            if !is_setting_preposition(&tokens, i) {
                let sig_id = format!("era:{}s", dec.0);
                if !excluded.contains(sig_id.as_str()) {
                    pq.year_range = Some(dec);
                    pq.year_signal_id = Some(sig_id.clone());
                    pq.year_label = Some(format!("{}s", dec.0));
                    push_sig(&mut pq.signals, sig_id, "era", format!("{}s", dec.0), true);
                    filter_consumed[i] = true;
                    break;
                }
            }
        }
        // Standalone release year unless setting/topic year ("movie about 1969 moon landing")
        if let Some(y) = parse_year(t) {
            if !is_setting_preposition(&tokens, i) && tokens.len() >= 2 {
                let sig_id = format!("era:{y}");
                if !excluded.contains(sig_id.as_str()) {
                    pq.year_range = Some((y, y));
                    pq.year_signal_id = Some(sig_id.clone());
                    pq.year_label = Some(y.to_string());
                    push_sig(&mut pq.signals, sig_id, "era", y.to_string(), true);
                    filter_consumed[i] = true;
                    strip_from_positive[i] = true;
                    break;
                }
            }
        }
        i += 1;
    }

    // 2. Runtime parser ("under 100m", "less than 2 hours", "over 150m")
    for idx in 0..tokens.len() {
        let t = tokens[idx];
        let is_lt = matches!(t, "under" | "<" | "<=" | "max") || (t == "less" && tokens.get(idx + 1) == Some(&"than"));
        let is_gt = matches!(t, "over" | ">" | ">=" | "min")
            || (matches!(t, "more" | "longer") && tokens.get(idx + 1) == Some(&"than"))
            || (t == "at" && tokens.get(idx + 1) == Some(&"least"));
        if !is_lt && !is_gt {
            continue;
        }
        let num_idx = if matches!(t, "less" | "more" | "longer" | "at") { idx + 2 } else { idx + 1 };
        let Some(&tok) = tokens.get(num_idx) else { continue };
        let parsed = parse_duration_token(tok, tokens.get(num_idx + 1).copied());
        if let Some((mins, consumed_unit)) = parsed {
            if is_lt && pq.max_runtime.is_none() {
                let sig_id = format!("runtime:u{mins}");
                if !excluded.contains(sig_id.as_str()) {
                    pq.max_runtime = Some(mins);
                    pq.runtime_signal_id = Some(sig_id.clone());
                    push_sig(&mut pq.signals, sig_id, "runtime", format!("Under {mins}m"), true);
                    let end = (num_idx + usize::from(consumed_unit)).min(tokens.len() - 1);
                    filter_consumed[idx..=end].fill(true);
                }
            } else if is_gt && pq.min_runtime.is_none() {
                let sig_id = format!("runtime:o{mins}");
                if !excluded.contains(sig_id.as_str()) {
                    pq.min_runtime = Some(mins);
                    pq.runtime_signal_id = Some(sig_id.clone());
                    push_sig(&mut pq.signals, sig_id, "runtime", format!("Over {mins}m"), true);
                    let end = (num_idx + usize::from(consumed_unit)).min(tokens.len() - 1);
                    filter_consumed[idx..=end].fill(true);
                }
            }
        }
    }

    // 3. Compound Media filter (respects "anime movie", "anime series", ignores "about making a movie")
    // Allow single-token media filter when extracted from a pivot like "movies like inception" or "anime like X".
    if tokens.len() >= 2 || pq.pivot_anchor_phrase.is_some() {
        let mut has_anime = false;
        let mut has_movie = false;
        let mut has_series = false;
        for (idx, &t) in tokens.iter().enumerate() {
            let clean = t.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            if clean == "anime" {
                has_anime = true;
                filter_consumed[idx] = true;
            } else if matches!(clean, "movie" | "movies" | "film" | "films") {
                let about_making = idx >= 2 && matches!(tokens[idx - 2], "making" | "about") && tokens[idx - 1] == "a";
                let buried_plot_noun = tokens.len() >= 8 && idx >= 3 && idx + 2 < tokens.len();
                if !about_making && !buried_plot_noun {
                    has_movie = true;
                    filter_consumed[idx] = true;
                }
            } else if matches!(clean, "series" | "show" | "shows" | "miniseries" | "tv") {
                let next_w =
                    tokens.get(idx + 1).copied().unwrap_or("").trim_matches(|c: char| !c.is_ascii_alphanumeric());
                let prev_w =
                    if idx > 0 { tokens[idx - 1].trim_matches(|c: char| !c.is_ascii_alphanumeric()) } else { "" };
                let tv_compound_noun = clean == "tv"
                    && matches!(
                        next_w,
                        "studio"
                            | "news"
                            | "host"
                            | "anchor"
                            | "station"
                            | "camera"
                            | "screen"
                            | "set"
                            | "network"
                            | "producer"
                            | "star"
                            | "commercial"
                            | "broadcast"
                            | "reporter"
                            | "personality"
                    );
                let show_plot_noun = clean == "show"
                    && matches!(
                        prev_w,
                        "talent"
                            | "game"
                            | "talk"
                            | "reality"
                            | "stage"
                            | "magic"
                            | "fashion"
                            | "cooking"
                            | "quiz"
                            | "tv"
                    )
                    && tokens.len() >= 7;
                if !tv_compound_noun && !show_plot_noun {
                    has_series = true;
                    filter_consumed[idx] = true;
                }
            }
        }
        let mc = match (has_anime, has_movie, has_series) {
            (true, true, false) => Some((MediaConstraint::AnimeMovie, "media:anime_movie", "Anime Movies")),
            (true, false, true) => Some((MediaConstraint::AnimeSeries, "media:anime_series", "Anime Series")),
            (true, _, _) => Some((MediaConstraint::Anime, "media:anime", "Anime")),
            (false, true, false) => Some((MediaConstraint::Movie, "media:movie", "Movies")),
            (false, false, true) => Some((MediaConstraint::Series, "media:series", "Shows")),
            _ => None,
        };
        if let Some((constraint, sig_id, lbl)) = mc {
            if !excluded.contains(sig_id) {
                pq.media_filter = Some(constraint);
                pq.media_signal_id = Some(sig_id.into());
                push_sig(&mut pq.signals, sig_id.into(), "media", lbl.into(), true);
            }
        }
    }

    // 4. Scope-aware multi-word & coordinated (`or`/`and`/`nor`) negation extraction
    // Handles: "not too scary thriller", "comedy movie not crude or gory",
    // "detective movie without intense action", "spy thriller without over the top action",
    // "sci-fi movie without space battles", "space survival without aliens".
    let mut neg_terms: Vec<String> = Vec::new();
    let mut idx = 0usize;
    while idx < tokens.len() {
        let t = tokens[idx];
        let is_neg_cue = matches!(t, "without" | "not" | "no" | "avoid" | "avoiding" | "minus" | "less");
        if is_neg_cue && idx + 1 < tokens.len() {
            let clause_start = idx;
            let mut j = idx + 1;
            let mut any_consumed = false;

            loop {
                // Skip intensifiers & compound modifiers before the negated head word
                let mod_start = j;
                while j < tokens.len() {
                    let clean_m = tokens[j].trim_matches(|c: char| !c.is_ascii_alphabetic() && c != '-');
                    if is_neg_modifier(clean_m) {
                        j += 1;
                    } else {
                        break;
                    }
                }
                // If modifiers ran to the end (e.g. "without jump"), step back 1 so the last modifier itself is negated
                if j >= tokens.len() && j > mod_start {
                    j = tokens.len() - 1;
                }
                if j >= tokens.len() {
                    break;
                }
                let target_raw = tokens[j].trim_matches(|c: char| !c.is_ascii_alphabetic());
                if target_raw.len() < 2 {
                    break;
                }
                let sig_id = format!("exclude:{target_raw}");
                if !excluded.contains(sig_id.as_str()) {
                    if let Some((lbl, axes, gmask)) = neg_target(target_raw) {
                        let grp: Vec<usize> = axes.iter().filter_map(|a| axis_index(a)).collect();
                        if !grp.is_empty() {
                            pq.neg_axis_groups.push(grp);
                        }
                        pq.neg_gmask |= gmask;
                        push_sig(&mut pq.signals, sig_id, "exclude", lbl.into(), false);
                    } else {
                        // Open-vocabulary negation ("without aliens", "without robots")
                        push_sig(&mut pq.signals, sig_id, "exclude", format!("No {target_raw}"), false);
                    }
                    // Include preceding compound noun modifier (e.g. "space" in "space battles", "jump" in "jump scares")
                    if j > mod_start {
                        let prev_m = tokens[j - 1].trim_matches(|c: char| !c.is_ascii_alphabetic());
                        if matches!(prev_m, "space" | "jump" | "gun" | "martial" | "love") {
                            neg_terms.push(prev_m.to_string());
                        }
                    }
                    neg_terms.push(target_raw.to_string());
                    any_consumed = true;
                }

                // Mark everything from clause_start..=j as skipped from positive_text
                for slot in skip_pos.iter_mut().take(j + 1).skip(clause_start) {
                    *slot = true;
                }
                j += 1;

                // Continue across coordinated negation ("not crude or gory", "without gore or violence", "no blood and gore")
                if j + 1 < tokens.len() && matches!(tokens[j], "or" | "nor" | "and") {
                    skip_pos[j] = true;
                    j += 1;
                    continue;
                }
                break;
            }

            if any_consumed {
                idx = j;
                continue;
            }
        }
        idx += 1;
    }

    // Build positive text (excluding negated spans and consumed release years) & open-vocab negative text
    let pos_tokens: Vec<&str> =
        tokens.iter().enumerate().filter(|(k, _)| !skip_pos[*k] && !strip_from_positive[*k]).map(|(_, t)| *t).collect();
    pq.positive_text = if pos_tokens.is_empty() {
        tokens.iter().enumerate().filter(|(k, _)| !skip_pos[*k]).map(|(_, t)| *t).collect::<Vec<_>>().join(" ")
    } else {
        pos_tokens.join(" ")
    };
    pq.negative_text = neg_terms.join(" ");

    // 5. Multi-word tone & idiom phrases on positive_text
    let pos_clean_spaced = pq
        .positive_text
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c.is_whitespace() { c } else { ' ' })
        .collect::<String>();
    let pos_norm = pos_clean_spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let padded_pos = format!(" {pos_norm} ");
    for &(phrase, sig_suffix, label, b_ax, a_ax) in multiword_tone_cues() {
        let needle = format!(" {phrase} ");
        if padded_pos.contains(&needle) {
            let sig_id = format!("tone:{sig_suffix}");
            if !excluded.contains(sig_id.as_str()) {
                push_sig(&mut pq.signals, sig_id, "tone", label.into(), false);
                for &ax in b_ax {
                    if let Some(ai) = axis_index(ax) {
                        if !pq.boost_axes.contains(&ai) {
                            pq.boost_axes.push(ai);
                        }
                    }
                }
                for &ax in a_ax {
                    if let Some(ai) = axis_index(ax) {
                        if !pq.anti_axes.contains(&ai) {
                            pq.anti_axes.push(ai);
                        }
                    }
                }
            }
        }
    }

    // 6. Single-word tones, countries, genres, soft era, quality/rating cues
    for (k, &t) in tokens.iter().enumerate() {
        if skip_pos[k] {
            continue;
        }
        let clean = t.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '+' && c != '.');
        if let Some(rating_acclaim) = parse_rating_cue(clean) {
            let sig_id = format!("quality:{clean}");
            if !excluded.contains(sig_id.as_str()) {
                pq.min_acclaim = Some(pq.min_acclaim.map_or(rating_acclaim, |v| v.max(rating_acclaim)));
                push_sig(&mut pq.signals, sig_id, "quality", clean.to_string(), false);
                filter_consumed[k] = true;
            }
        }
        if let Some((code, lbl)) = country_cue(clean) {
            let sig_id = format!("country:{code}");
            if !excluded.contains(sig_id.as_str()) {
                if !pq.want_countries.contains(&code) {
                    pq.want_countries.push(code);
                }
                push_sig(&mut pq.signals, sig_id, "country", lbl.into(), false);
                filter_consumed[k] = true;
            }
        }
        // On long plot descriptions ("poor korean family infiltrates a rich household"),
        // bare "family" is a plot noun, not a Family/kids genre request unless paired with a media/genre word.
        let skip_plot_family = clean == "family"
            && tokens.len() >= 6
            && !tokens.get(k + 1).is_some_and(|&w| {
                matches!(
                    w,
                    "movie"
                        | "movies"
                        | "film"
                        | "films"
                        | "friendly"
                        | "comedy"
                        | "night"
                        | "show"
                        | "shows"
                        | "anime"
                )
            });
        let gm = if skip_plot_family { 0 } else { genre_cue_mask(clean) };
        if gm != 0 {
            let sig_id = format!("genre:{clean}");
            if !excluded.contains(sig_id.as_str()) {
                pq.want_gmask |= gm;
                if let Some(gl) = genre_label(clean) {
                    push_sig(&mut pq.signals, sig_id, "genre", gl.into(), false);
                }
                filter_consumed[k] = true;
            }
        }
        if let Some((sig_suffix, lbl, b_ax, a_ax)) = single_tone_cue(clean) {
            let sig_id = format!("tone:{sig_suffix}");
            if !excluded.contains(sig_id.as_str()) {
                push_sig(&mut pq.signals, sig_id, "tone", lbl.into(), false);
                for &ax in b_ax {
                    if let Some(ai) = axis_index(ax) {
                        if !pq.boost_axes.contains(&ai) {
                            pq.boost_axes.push(ai);
                        }
                    }
                }
                for &ax in a_ax {
                    if let Some(ai) = axis_index(ax) {
                        if !pq.anti_axes.contains(&ai) {
                            pq.anti_axes.push(ai);
                        }
                    }
                }
            }
        }
        if matches!(clean, "old" | "older" | "vintage" | "classic" | "classics") && !excluded.contains("era:classic") {
            pq.want_old = true;
            push_sig(&mut pq.signals, "era:classic".into(), "era", "Classic era".into(), false);
            filter_consumed[k] = true;
        }
        if matches!(clean, "recent" | "newer" | "newest" | "modern" | "latest") && !excluded.contains("era:recent") {
            pq.want_recent = true;
            push_sig(&mut pq.signals, "era:recent".into(), "era", "Recent".into(), false);
            filter_consumed[k] = true;
        }
        if matches!(clean, "best" | "greatest" | "acclaimed" | "masterpiece" | "masterpieces")
            && !excluded.contains("quality:top_rated")
        {
            pq.want_top = true;
            push_sig(&mut pq.signals, "quality:top_rated".into(), "quality", "Top rated".into(), false);
            filter_consumed[k] = true;
        }
        if matches!(clean, "underrated" | "overlooked") && !excluded.contains("quality:hidden_gems") {
            pq.want_gem = true;
            push_sig(&mut pq.signals, "quality:hidden_gems".into(), "quality", "Hidden gems".into(), false);
            filter_consumed[k] = true;
        }
    }

    if (pos_norm.contains("top rated") || pos_norm.contains("highest rated")) && !excluded.contains("quality:top_rated")
    {
        pq.want_top = true;
        push_sig(&mut pq.signals, "quality:top_rated".into(), "quality", "Top rated".into(), false);
    }
    if (pos_norm.contains("hidden gem") || pos_norm.contains("hidden gems"))
        && !excluded.contains("quality:hidden_gems")
    {
        pq.want_gem = true;
        push_sig(&mut pq.signals, "quality:hidden_gems".into(), "quality", "Hidden gems".into(), false);
    }

    pq.has_explicit_filter = pq.year_range.is_some()
        || pq.max_runtime.is_some()
        || pq.min_runtime.is_some()
        || pq.media_filter.is_some()
        || !pq.neg_axis_groups.is_empty()
        || !pq.negative_text.is_empty()
        || pq.pivot_anchor_phrase.is_some()
        || pq.want_top
        || pq.want_gem
        || pq.min_acclaim.is_some();

    pq.has_descriptor = pq.has_explicit_filter
        || !pq.boost_axes.is_empty()
        || !pq.want_countries.is_empty()
        || pq.want_gmask != 0
        || pq.want_old
        || pq.want_recent;

    pq.unconsumed_text = tokens
        .iter()
        .enumerate()
        .filter(|(k, _)| !filter_consumed[*k] && !skip_pos[*k])
        .map(|(_, t)| *t)
        .collect::<Vec<_>>()
        .join(" ");

    // Check if every non-stopword token was consumed by structured filters (e.g. "90s scifi movies 8+")
    let remaining_content = tokens.iter().enumerate().any(|(k, &t)| {
        !filter_consumed[k]
            && !skip_pos[k]
            && t.len() > 2
            && !matches!(t, "top" | "rated" | "highest" | "hidden" | "gem" | "gems" | "the" | "and" | "with" | "from")
    });
    pq.is_filter_browse = !remaining_content
        && pq.pivot_anchor_phrase.is_none()
        && pq.boost_axes.is_empty()
        && pq.negative_text.is_empty()
        && (pq.year_range.is_some()
            || pq.media_filter.is_some()
            || pq.want_gmask != 0
            || !pq.want_countries.is_empty()
            || pq.max_runtime.is_some()
            || pq.min_acclaim.is_some()
            || pq.want_top
            || pq.want_gem);

    pq
}

fn parse_duration_token(tok: &str, next: Option<&str>) -> Option<(u16, bool)> {
    if let Some(m) = tok.strip_suffix("mins").or_else(|| tok.strip_suffix("min")).or_else(|| tok.strip_suffix('m')) {
        if let Ok(mins) = m.parse::<u16>() {
            if (15..=360).contains(&mins) {
                return Some((mins, false));
            }
        }
    } else if let Some(h) = tok.strip_suffix("hrs").or_else(|| tok.strip_suffix("hr")).or_else(|| tok.strip_suffix('h'))
    {
        if let Ok(hrs) = h.parse::<f32>() {
            let mins = (hrs * 60.0).round() as u16;
            if (30..=360).contains(&mins) {
                return Some((mins, false));
            }
        }
    } else if let Ok(val) = tok.parse::<f32>() {
        let unit = next.unwrap_or("");
        if matches!(unit, "m" | "min" | "mins" | "minute" | "minutes") {
            let mins = val.round() as u16;
            if (15..=360).contains(&mins) {
                return Some((mins, true));
            }
        }
        if matches!(unit, "h" | "hr" | "hrs" | "hour" | "hours") {
            let mins = (val * 60.0).round() as u16;
            if (30..=360).contains(&mins) {
                return Some((mins, true));
            }
        }
    }
    None
}
