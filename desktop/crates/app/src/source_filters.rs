//! What sources can be narrowed to and sorted by, as the menu of the filters button.

use crate::flags::picture;
use crate::sources::FilterDelta;
use crate::symbols;
use gpui::{App, SharedString};
use polarity_backend::choice::{Choice, Counts, Order, language};
use polarity_backend::words::t;
use uiui::{Menu, MenuItem, Symbol};

/// The item that takes all of it back.
pub const CLEAR: &str = "filters clear";

/// One kind of thing to choose, with a menu of its own.
struct Section {
    id: &'static str,
    name: &'static str,
    symbol: Symbol,
    offers: Vec<Offer>,
}

struct Offer {
    id: SharedString,
    name: SharedString,
    /// The code of a language.
    language: Option<&'static str>,
    count: Option<usize>,
    is_chosen: bool,
    /// What changes when it is chosen.
    delta: FilterDelta,
}

impl Section {
    fn new(id: &'static str, name: &'static str, symbol: Symbol) -> Self {
        Self { id, name, symbol, offers: Vec::new() }
    }

    fn offer(&mut self, name: impl Into<SharedString>, count: Option<usize>, is_chosen: bool, delta: FilterDelta) {
        let name = name.into();
        let id = format!("filters {} {name}", self.id).into();
        self.offers.push(Offer { id, name, language: None, count, is_chosen, delta });
    }

    /// What is chosen of it, in a line.
    fn chosen(&self) -> SharedString {
        let names: Vec<_> =
            self.offers.iter().filter(|offer| offer.is_chosen).map(|offer| offer.name.as_ref()).collect();
        if names.is_empty() { t("Any").into() } else { names.join(", ").into() }
    }

    fn item(&self, cx: &App) -> MenuItem {
        let rows = self.offers.iter().map(|offer| {
            let row = MenuItem::new(offer.id.clone(), offer.name.clone()).checked(offer.is_chosen).keeps_open();
            let row = match offer.count {
                Some(count) => row.badge(count.to_string()),
                None => row,
            };
            let row = match offer.language.and_then(|code| picture(code, cx)) {
                Some(flag) => row.picture(flag),
                None => row,
            };
            if offer.count == Some(0) && !offer.is_chosen { row.disabled() } else { row }
        });
        let menu = Menu::new().section(rows.collect::<Vec<_>>());
        MenuItem::new(self.id, self.name).subtitle(self.chosen()).symbol(self.symbol).submenu(menu)
    }
}

/// Everything there is to choose. What is chosen is taken back by the first of its section, or by itself where
/// more than one can be chosen.
fn sections(choice: &Choice, counts: &Counts) -> Vec<Section> {
    let mut sort = Section::new("sort", t("Sort by"), symbols::SORT);
    for order in Order::ALL {
        sort.offer(order.title(), None, choice.order == order, FilterDelta::Order(order));
    }
    let mut audio = Section::new("audio", t("Audio"), symbols::WAVES);
    audio.offer(t("Any"), None, choice.language.is_none(), FilterDelta::Language(None));
    for &(code, count) in &counts.languages {
        audio.offer(language(code), Some(count), choice.language == Some(code), FilterDelta::Language(Some(code)));
        audio.offers.last_mut().expect("it was just put there").language = Some(code);
    }
    let mut size = Section::new("size", t("Size"), symbols::DISK);
    size.offer(t("Any"), None, choice.size.is_none(), FilterDelta::Size(None));
    for &(range, count) in &counts.sizes {
        size.offer(t(range.title), Some(count), choice.size == Some(range), FilterDelta::Size(Some(range)));
    }
    let mut features = Section::new("features", t("Features"), symbols::SPARKLE);
    for &(feature, count) in &counts.features {
        features.offer(feature, Some(count), choice.features.contains(&feature), FilterDelta::Feature(feature));
    }
    let mut release = Section::new("release", t("Release"), symbols::PEOPLE);
    release.offer(t("Any"), None, choice.group.is_none(), FilterDelta::Group(None));
    for (group, count) in &counts.groups {
        let is_chosen = choice.group.as_ref() == Some(group);
        release.offer(group.clone(), Some(*count), is_chosen, FilterDelta::Group(Some(group.clone())));
    }
    // With only one there is nothing to choose, except for how they are sorted.
    let lots =
        [counts.languages.len() > 1, counts.sizes.len() > 1, !counts.features.is_empty(), counts.groups.len() > 1];
    let narrow = [audio, size, features, release].into_iter().zip(lots).filter(|(_, is_there)| *is_there);
    [sort].into_iter().chain(narrow.map(|(section, _)| section)).collect()
}

pub fn menu(choice: &Choice, counts: &Counts, cx: &App) -> Menu {
    let all: Vec<_> = sections(choice, counts).iter().map(|section| section.item(cx)).collect();
    let menu = Menu::new().section(all);
    if choice.filters() == 0 {
        return menu;
    }
    menu.section([MenuItem::new(CLEAR, t("Clear Filters")).symbol(Symbol::XMARK).keeps_open()])
}

/// What an item of the menu changes.
pub fn delta(id: &str, choice: &Choice, counts: &Counts) -> Option<FilterDelta> {
    let mut offers = sections(choice, counts).into_iter().flat_map(|section| section.offers);
    offers.find(|offer| offer.id == id).map(|offer| offer.delta)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn the_menu_says_what_is_chosen(cx: &mut gpui::TestAppContext) {
        let counts = Counts {
            languages: vec![("en", 4), ("nl", 2)],
            features: vec![("HDR", 3), ("Atmos", 0)],
            ..Counts::default()
        };
        let mut choice = Choice::default();
        let names = |menu: &Menu| -> Vec<_> {
            menu.sections.iter().flat_map(|section| &section.items).map(|item| item.id.to_string()).collect()
        };
        let whole = cx.update(|cx| menu(&choice, &counts, cx));
        assert_eq!(names(&whole), ["sort", "audio", "features"]);
        let dutch = whole.item("audio").and_then(|audio| audio.submenu.as_ref()).map(|menu| names(menu)[2].clone());
        let dutch = dutch.expect("a language");
        let Some(FilterDelta::Language(code)) = delta(&dutch, &choice, &counts) else { panic!("not a language") };
        assert_eq!(code, Some("nl"));
        (choice.language, choice.features) = (code, vec!["HDR"]);
        let whole = cx.update(|cx| menu(&choice, &counts, cx));
        assert_eq!(names(&whole), ["sort", "audio", "features", CLEAR]);
        assert!(whole.item(&dutch).is_some_and(|item| item.checked && item.keeps_open));
        assert_eq!(whole.item("features").and_then(|item| item.subtitle.clone()).as_deref(), Some("HDR"));
        assert!(whole.item("filters features Atmos").is_some_and(|item| !item.enabled));
    }
}
