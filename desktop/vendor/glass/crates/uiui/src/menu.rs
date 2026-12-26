//! What a menu holds.

use crate::glass::Appearance;
use crate::symbol::Symbol;
use gpui::SharedString;
use std::rc::Rc;
use uiui_render::geometry::Size;
use uiui_render::layer::Layer;

/// The items of a menu, in sections with a line between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Menu {
    pub title: Option<SharedString>,
    pub sections: Vec<MenuSection>,
}

impl Menu {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn section(mut self, section: impl Into<MenuSection>) -> Self {
        self.sections.push(section.into());
        self
    }

    /// Finds an item by its id, also in submenus.
    pub fn item(&self, id: &str) -> Option<&MenuItem> {
        self.sections.iter().flat_map(|section| &section.items).find_map(|item| match &item.submenu {
            Some(submenu) if item.id != id => submenu.item(id),
            _ => (item.id == id).then_some(item),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuLayout {
    /// One below the other.
    #[default]
    Rows,
    /// The first three side by side, each with its title below its symbol.
    Medium,
    /// The first four side by side, only with their symbols.
    Small,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MenuSection {
    pub title: Option<SharedString>,
    pub layout: MenuLayout,
    pub items: Vec<MenuItem>,
}

impl MenuSection {
    pub fn new(items: impl IntoIterator<Item = MenuItem>) -> Self {
        Self { items: items.into_iter().collect(), ..Self::default() }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn layout(mut self, layout: MenuLayout) -> Self {
        self.layout = layout;
        self
    }
}

impl<I: IntoIterator<Item = MenuItem>> From<I> for MenuSection {
    fn from(items: I) -> Self {
        Self::new(items)
    }
}

/// What draws a small picture on a menu or a dialog, in points and from its upper left corner.
#[derive(Clone)]
pub struct MenuPicture {
    draw: Rc<dyn Fn(Appearance) -> Layer>,
    size: Size,
}

impl MenuPicture {
    /// How large they are if nobody says otherwise.
    pub const SIZE: Size = Size { width: 44.0, height: 30.0 };

    pub fn new(draw: impl Fn(Appearance) -> Layer + 'static) -> Self {
        Self::sized(Self::SIZE, draw)
    }

    /// One of another size, such as a flag. The text begins behind the widest of a menu.
    pub fn sized(size: Size, draw: impl Fn(Appearance) -> Layer + 'static) -> Self {
        Self { draw: Rc::new(draw), size }
    }

    pub(crate) fn size(&self) -> Size {
        self.size
    }

    pub(crate) fn layer(&self, appearance: Appearance) -> Layer {
        (self.draw)(appearance)
    }
}

impl std::fmt::Debug for MenuPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MenuPicture")
    }
}

impl PartialEq for MenuPicture {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.draw, &other.draw)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    /// Told when the item is chosen. Has to differ from every other id in the menu.
    pub id: SharedString,
    pub title: SharedString,
    pub subtitle: Option<SharedString>,
    /// Stands at the end of the row, such as how many there are.
    pub badge: Option<SharedString>,
    pub symbol: Option<Symbol>,
    /// Stands where the symbol would, such as the cover of a list.
    pub picture: Option<MenuPicture>,
    /// Shown instead of `symbol` while the item is checked.
    pub checked_symbol: Option<Symbol>,
    pub checked: bool,
    pub destructive: bool,
    pub enabled: bool,
    /// It only tells something, as clearly as the others.
    pub is_note: bool,
    /// Whether the menu stays when the item is chosen.
    pub keeps_open: bool,
    pub submenu: Option<Rc<Menu>>,
}

impl MenuItem {
    pub fn new(id: impl Into<SharedString>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            badge: None,
            symbol: None,
            picture: None,
            checked_symbol: None,
            checked: false,
            destructive: false,
            enabled: true,
            is_note: false,
            keeps_open: false,
            submenu: None,
        }
    }

    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    pub fn symbol(mut self, symbol: Symbol) -> Self {
        self.symbol = Some(symbol);
        self
    }

    pub fn picture(mut self, picture: MenuPicture) -> Self {
        self.picture = Some(picture);
        self
    }

    pub fn checked_symbol(mut self, symbol: Symbol) -> Self {
        self.checked_symbol = Some(symbol);
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }

    /// Makes it words to read, and nothing to choose.
    pub fn note(mut self) -> Self {
        (self.enabled, self.is_note) = (false, true);
        self
    }

    pub fn keeps_open(mut self) -> Self {
        self.keeps_open = true;
        self
    }

    /// Makes the item open another menu.
    pub fn submenu(mut self, menu: Menu) -> Self {
        self.submenu = Some(Rc::new(menu));
        self
    }

    pub(crate) fn shown_symbol(&self) -> Option<Symbol> {
        self.checked_symbol.filter(|_| self.checked).or(self.symbol)
    }
}
