//! What the keys do, and which ones the user wants for it.

use gpui::Keystroke;
use polarity_backend::words::t;
use std::collections::BTreeMap;

/// Keys that are not the ones the app came with, by what they do.
pub type Changed = BTreeMap<String, Vec<String>>;

/// How many shortcuts one thing has at most.
pub const MOST: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// While a film plays.
    Player,
    /// On the pages.
    App,
}

macro_rules! acts {
    ($($name:ident: $group:ident, $id:literal, t($label:literal), $keys:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Act { $($name),* }

        impl Act {
            pub const ALL: &'static [Self] = &[$(Self::$name),*];

            pub fn group(self) -> Group {
                match self { $(Self::$name => Group::$group),* }
            }

            /// By what it is remembered. It never changes.
            fn id(self) -> &'static str {
                match self { $(Self::$name => $id),* }
            }

            pub fn label(self) -> &'static str {
                match self { $(Self::$name => t($label)),* }
            }

            /// The keys it comes with.
            fn first(self) -> &'static [&'static str] {
                match self { $(Self::$name => &$keys),* }
            }
        }
    };
}

acts! {
    Play: Player, "play", t("Play or pause"), ["space", "k"];
    Back: Player, "back", t("Skip back"), ["left", "j"];
    Forward: Player, "forward", t("Skip forward"), ["right", "l"];
    Start: Player, "start", t("Go to the start"), ["home"];
    Louder: Player, "louder", t("Volume up"), ["up"];
    Quieter: Player, "quieter", t("Volume down"), ["down"];
    Mute: Player, "mute", t("Mute"), ["m"];
    FullScreen: Player, "fullscreen", t("Full screen"), ["f"];
    Small: Player, "small", t("Picture in picture"), ["i"];
    Skip: Player, "skip", t("Skip an intro or a recap"), ["s"];
    Next: Player, "next", t("Next episode"), ["n"];
    Previous: Player, "previous", t("Previous episode"), ["p"];
    Episodes: Player, "episodes", t("Episodes"), ["e"];
    Sources: Player, "sources", t("Change source"), ["o"];
    Subtitles: Player, "subtitles", t("Subtitles"), ["c"];
    Audio: Player, "audio", t("Audio"), ["a"];
    Slower: Player, "slower", t("Slower"), ["["];
    Faster: Player, "faster", t("Faster"), ["]"];
    Crop: Player, "crop", t("Crop black bars"), ["z"];
    Again: Player, "again", t("Say again"), ["r"];
    Repeat: Player, "repeat", t("Repeat the line"), ["shift-r"];
    Find: Player, "find", t("Find a line"), ["/", "ctrl-f"];
    Tv: App, "tv", t("TV mode"), ["f10"];
    Search: App, "search", t("Search"), ["/", "ctrl-f"];
    Open: App, "open", t("Open a file"), ["ctrl-o"];
    Settings: App, "settings", t("Settings"), ["ctrl-,"];
    Home: App, "home", t("Home"), ["ctrl-1"];
    Movies: App, "movies", t("Movies"), ["ctrl-2"];
    Shows: App, "shows", t("Shows"), ["ctrl-3"];
    Anime: App, "anime", t("Anime"), ["ctrl-4"];
    Library: App, "library", t("Library"), ["ctrl-5"];
}

/// How the keys that are held are called on this system.
const HELD: [&str; 4] =
    if cfg!(target_os = "macos") { ["⌘", "⌥", "⇧", "⌃"] } else { ["Ctrl", "Alt", "Shift", "Win"] };

/// What was pressed, such as `ctrl-shift-k`. That is ⌘ on a Mac, where Ctrl does what the Windows key does elsewhere.
pub fn stroke(pressed: &Keystroke) -> String {
    let held = pressed.modifiers;
    let [main, other] =
        if cfg!(target_os = "macos") { [held.platform, held.control] } else { [held.control, held.platform] };
    let mut letters = pressed.key.chars();
    // Some keyboards have signs such as `/` behind Shift, and others don't.
    let is_sign = letters.next().is_some_and(|letter| !letter.is_alphanumeric()) && letters.next().is_none();
    let held = [(main, "ctrl-"), (held.alt, "alt-"), (held.shift && !is_sign, "shift-"), (other, "win-")];
    held.into_iter().filter(|(is_held, _)| *is_held).map(|(_, name)| name).chain([pressed.key.as_str()]).collect()
}

fn parts(stroke: &str) -> ([&'static str; 4], usize, &str) {
    let mut left = stroke;
    let mut held = [""; 4];
    let mut count = 0;
    for (start, name) in ["ctrl-", "alt-", "shift-", "win-"].into_iter().zip(HELD) {
        if let Some(rest) = left.strip_prefix(start).filter(|rest| !rest.is_empty()) {
            held[count] = name;
            count += 1;
            left = rest;
        }
    }
    (held, count, left)
}

/// Whether it writes something where one can write.
pub fn is_writing(stroke: &str) -> bool {
    let (held, count, key) = parts(stroke);
    (key.chars().count() == 1 || key == "space") && held[..count].iter().all(|name| *name == HELD[2])
}

/// What is written on each of its keys, those that are held first.
pub fn caps(stroke: &str) -> Vec<String> {
    let (mut held, count, key) = parts(stroke);
    if cfg!(target_os = "macos") {
        // The order Apple writes them in.
        held[..count].sort_by_key(|name| ["⌃", "⌥", "⇧", "⌘"].iter().position(|one| one == name));
    }
    held[..count].iter().map(|name| (*name).to_owned()).chain([written(key)]).collect()
}

/// As it is read in words.
pub fn name(stroke: &str) -> String {
    caps(stroke).join(if cfg!(target_os = "macos") { "" } else { " + " })
}

fn written(key: &str) -> String {
    match key {
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "space" => t("Space").to_owned(),
        "pageup" => t("Page Up").to_owned(),
        "pagedown" => t("Page Down").to_owned(),
        _ => key.chars().take(1).flat_map(char::to_uppercase).chain(key.chars().skip(1)).collect(),
    }
}

fn has_key(act: Act, stroke: &str, changed: &Changed) -> bool {
    match changed.get(act.id()) {
        Some(keys) => keys.iter().any(|key| key == stroke),
        None => act.first().contains(&stroke),
    }
}

/// The keys of an act.
pub fn of(act: Act, changed: &Changed) -> Vec<String> {
    changed.get(act.id()).cloned().unwrap_or_else(|| act.first().iter().map(|key| (*key).to_owned()).collect())
}

/// What a stroke does.
pub fn act(stroke: &str, group: Group, changed: &Changed) -> Option<Act> {
    Act::ALL.iter().copied().find(|act| act.group() == group && has_key(*act, stroke, changed))
}

/// Whether a stroke is one that gets around everywhere, and can't do anything else.
pub fn is_taken(stroke: &str, group: Group) -> bool {
    const ALWAYS: [&str; 7] = ["escape", "tab", "shift-tab", "enter", "backspace", "delete", "f11"];
    const ON_PAGES: [&str; 10] =
        ["left", "right", "up", "down", "space", "home", "end", "pageup", "pagedown", "alt-left"];
    ALWAYS.contains(&stroke) || stroke == "alt-f4" || group == Group::App && ON_PAGES.contains(&stroke)
}

fn set(act: Act, keys: Vec<String>, changed: &mut Changed) {
    if keys == act.first() {
        changed.remove(act.id());
    } else {
        changed.insert(act.id().to_owned(), keys);
    }
}

/// Puts a stroke in the place of the one at `index`, or adds it. Returns what had it before.
pub fn give(act: Act, index: usize, stroke: String, changed: &mut Changed) -> Option<Act> {
    let before = self::act(&stroke, act.group(), changed).filter(|before| *before != act);
    if let Some(before) = before {
        let left = of(before, changed).into_iter().filter(|key| *key != stroke).collect();
        set(before, left, changed);
    }
    let mut keys = of(act, changed);
    match keys.iter().position(|key| *key == stroke) {
        Some(_) => return None,
        None if index < keys.len() => keys[index] = stroke,
        None => keys.push(stroke),
    }
    keys.truncate(MOST);
    set(act, keys, changed);
    before
}

/// Puts right what came from an older app: a key that can't be used is left out, and one that something was given
/// is taken from whatever only came with it.
pub fn settle(changed: &mut Changed) {
    let given: Vec<_> = Act::ALL.iter().filter_map(|act| Some((*act, changed.get(act.id())?.clone()))).collect();
    let mut taken: Vec<(Group, String)> = Vec::new();
    for (act, keys) in &given {
        let is_free = |key: &String| !is_taken(key, act.group()) && !taken.contains(&(act.group(), key.clone()));
        let left: Vec<_> = keys.iter().filter(|key| is_free(key)).take(MOST).cloned().collect();
        taken.extend(left.iter().map(|key| (act.group(), key.clone())));
        if left.is_empty() && !keys.is_empty() {
            changed.remove(act.id());
        } else {
            set(*act, left, changed);
        }
    }
    for act in Act::ALL.iter().filter(|act| !given.iter().any(|(given, _)| given == *act)) {
        let is_free = |key: &String| !taken.contains(&(act.group(), key.clone()));
        let left = of(*act, changed).into_iter().filter(is_free).collect();
        set(*act, left, changed);
    }
}

pub fn take(act: Act, index: usize, changed: &mut Changed) {
    let mut keys = of(act, changed);
    if index < keys.len() {
        keys.remove(index);
        set(act, keys, changed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressed(keys: &'static str) -> String {
        stroke(&Keystroke::parse(keys).unwrap())
    }

    #[test]
    fn no_two_things_come_with_the_same_key() {
        assert_eq!(act("r", Group::Player, &Changed::new()), Some(Act::Again));
        assert_eq!(act("shift-r", Group::Player, &Changed::new()), Some(Act::Repeat));
        assert_eq!(act("/", Group::Player, &Changed::new()), Some(Act::Find));
        assert_eq!(act("ctrl-f", Group::Player, &Changed::new()), Some(Act::Find));
        for one in Act::ALL {
            for key in one.first() {
                assert_eq!(act(key, one.group(), &Changed::new()), Some(*one), "{key}");
                assert!(!is_taken(key, one.group()), "{key}");
            }
            assert_eq!(Act::ALL.iter().filter(|other| other.id() == one.id()).count(), 1);
        }
    }

    #[test]
    fn strokes_are_written_and_read() {
        let [main, minus] =
            if cfg!(target_os = "macos") { ["cmd-shift-k", "cmd--"] } else { ["ctrl-shift-k", "ctrl--"] };
        let [main, minus] = [main, minus].map(pressed);
        assert_eq!([main, pressed("shift-/"), pressed("shift-n"), minus], ["ctrl-shift-k", "/", "shift-n", "ctrl--"]);
        let names = ["ctrl-shift-k", "ctrl--", "left", "space", "f5", "alt-pageup"].map(name);
        let written = if cfg!(target_os = "macos") {
            ["⇧⌘K", "⌘-", "←", "Space", "F5", "⌥Page Up"]
        } else {
            ["Ctrl + Shift + K", "Ctrl + -", "←", "Space", "F5", "Alt + Page Up"]
        };
        assert_eq!(names, written);
        assert_eq!(["/", "shift-n", "space", "ctrl-f", "f5"].map(is_writing), [true, true, true, false, false]);
    }

    #[test]
    fn keys_of_an_older_app_find_their_place() {
        let keys = |keys: &[&str]| keys.iter().map(|key| (*key).to_owned()).collect::<Vec<_>>();
        let mut changed = Changed::from([
            ("mute".into(), keys(&["a"])),
            ("fullscreen".into(), keys(&["f11"])),
            ("skip".into(), keys(&["escape", "i", "u", "y"])),
            ("next".into(), keys(&["i", "n"])),
            ("episodes".into(), keys(&[])),
            ("search".into(), keys(&["/", "ctrl-k"])),
        ]);
        settle(&mut changed);
        let expected = Changed::from([
            ("mute".into(), keys(&["a"])),
            ("audio".into(), keys(&[])),
            ("small".into(), keys(&[])),
            ("skip".into(), keys(&["i", "u"])),
            ("episodes".into(), keys(&[])),
            ("search".into(), keys(&["/", "ctrl-k"])),
        ]);
        assert_eq!(changed, expected);
        assert_eq!(act("a", Group::Player, &changed), Some(Act::Mute));
        assert_eq!(of(Act::FullScreen, &changed), ["f"], "one that can't be used is as good as none");
        settle(&mut changed);
        assert_eq!(changed, expected, "it is done once");
        let mut none = Changed::new();
        settle(&mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn a_key_moves_from_one_thing_to_another() {
        let mut changed = Changed::new();
        assert_eq!(give(Act::Skip, 0, "n".into(), &mut changed), Some(Act::Next));
        assert_eq!((of(Act::Skip, &changed), of(Act::Next, &changed)), (vec!["n".to_owned()], vec![]));
        assert_eq!((act("n", Group::Player, &changed), act("s", Group::Player, &changed)), (Some(Act::Skip), None));
        assert_eq!(give(Act::Search, 2, "n".into(), &mut changed), None, "pages have keys of their own");
        assert_eq!(of(Act::Search, &changed), ["/", "ctrl-f"], "there is no room for a third one");
        assert_eq!(give(Act::Next, 0, "n".into(), &mut changed), Some(Act::Skip));
        assert_eq!(give(Act::Skip, 0, "s".into(), &mut changed), None);
        assert!(changed.is_empty(), "all is as it came: {changed:?}");
        take(Act::Play, 0, &mut changed);
        assert_eq!(of(Act::Play, &changed), ["k"]);
        assert_eq!(act("space", Group::Player, &changed), None);
    }
}
