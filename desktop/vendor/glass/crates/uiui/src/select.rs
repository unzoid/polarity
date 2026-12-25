//! A button that shows one of several options and opens the others as a menu.

use crate::control::ValueChanged;
use crate::glass_button::{GlassButton, GlassButtonEvent, GlassButtonSize};
use crate::menu::{Menu, MenuItem, MenuSection};
use crate::presentation::{PresentationHost, PresentationResult};
use crate::symbol::Symbol;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, Render, SharedString,
    Window,
};

#[derive(Clone, Debug, PartialEq)]
pub struct SelectOption {
    /// Told when the option is chosen. Has to differ from that of every other option.
    pub id: SharedString,
    pub title: SharedString,
    pub symbol: Option<Symbol>,
    /// Stands at the end of its row in the menu, such as how many there are.
    pub badge: Option<SharedString>,
    pub enabled: bool,
}

impl SelectOption {
    pub fn new(id: impl Into<SharedString>, title: impl Into<SharedString>) -> Self {
        Self { id: id.into(), title: title.into(), symbol: None, badge: None, enabled: true }
    }

    pub fn symbol(mut self, symbol: Symbol) -> Self {
        self.symbol = Some(symbol);
        self
    }

    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }
}

impl From<&'static str> for SelectOption {
    fn from(title: &'static str) -> Self {
        Self::new(title, title)
    }
}

/// Emits [`ValueChanged`] with the id of the option the user chooses.
pub struct Select {
    host: Entity<PresentationHost>,
    button: Entity<GlassButton>,
    label: SharedString,
    options: Vec<SelectOption>,
    selected: Option<SharedString>,
    placeholder: SharedString,
    open: bool,
}

impl EventEmitter<ValueChanged<SharedString>> for Select {}

/// All that the button may have to show.
fn titles(options: &[SelectOption], placeholder: &SharedString) -> Vec<SharedString> {
    options.iter().map(|option| option.title.clone()).chain([placeholder.clone()]).collect()
}

impl Select {
    /// The options open on `host`. `label` is the title above them, and told to assistive tools.
    /// Nothing is selected yet.
    pub fn new(
        host: Entity<PresentationHost>,
        label: impl Into<SharedString>,
        options: impl IntoIterator<Item = impl Into<SelectOption>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let options: Vec<SelectOption> = options.into_iter().map(Into::into).collect();
        let placeholder = SharedString::from("Select");
        let titles = titles(&options, &placeholder);
        let button = cx.new(|cx| GlassButton::title(placeholder.clone(), cx).opens_menu().with_chevrons(titles));
        cx.subscribe_in(&button, window, |select, button, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                select.open = true;
                let (menu, button) = (select.menu(), button.clone());
                select.host.update(cx, |host, cx| host.present_menu(menu, button, window, cx));
            }
        })
        .detach();
        cx.subscribe(&host, |select, _, result: &PresentationResult, cx| {
            if std::mem::take(&mut select.open)
                && let PresentationResult::Action(id) = result
                && select.selected.as_ref() != Some(id)
            {
                select.set_selected(Some(id.clone()), cx);
                cx.emit(ValueChanged(id.clone()));
            }
        })
        .detach();
        let mut select = Self { host, button, label: label.into(), options, selected: None, placeholder, open: false };
        select.show(cx);
        select
    }

    /// Shows this option from the start.
    pub fn select(mut self, id: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        self.set_selected(Some(id.into()), cx);
        self
    }

    pub fn size(self, size: GlassButtonSize, cx: &mut Context<Self>) -> Self {
        self.button.update(cx, |button, cx| button.set_size(size, cx));
        self
    }

    pub fn selected(&self) -> Option<&SharedString> {
        self.selected.as_ref()
    }

    /// Shows the option with this id, or none.
    pub fn set_selected(&mut self, id: Option<SharedString>, cx: &mut Context<Self>) {
        self.selected = id;
        self.show(cx);
        cx.notify();
    }

    /// Offers other options. What is selected stays so.
    pub fn set_options(&mut self, options: impl IntoIterator<Item = impl Into<SelectOption>>, cx: &mut Context<Self>) {
        let options: Vec<SelectOption> = options.into_iter().map(Into::into).collect();
        if options != self.options {
            let titles = titles(&options, &self.placeholder);
            self.button.update(cx, |button, cx| button.set_chevrons(titles, cx));
            self.options = options;
            self.show(cx);
            cx.notify();
        }
    }

    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.button.update(cx, |button, cx| button.set_enabled(enabled, cx));
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        let chosen = self.options.iter().find(|option| Some(&option.id) == self.selected.as_ref());
        let title = chosen.map_or(&self.placeholder, |option| &option.title).clone();
        let symbol = chosen.and_then(|option| option.symbol);
        let label = SharedString::from(format!("{}, {title}", self.label));
        self.button.update(cx, |button, cx| {
            button.set_title(title, cx);
            button.set_symbol(symbol, cx);
            button.set_accessibility_label(label, cx);
        });
    }

    fn menu(&self) -> Menu {
        let items = self.options.iter().map(|option| MenuItem {
            symbol: option.symbol,
            badge: option.badge.clone(),
            enabled: option.enabled,
            ..MenuItem::new(option.id.clone(), option.title.clone()).checked(self.selected.as_ref() == Some(&option.id))
        });
        Menu::new().title(self.label.clone()).section(MenuSection::new(items))
    }
}

impl Focusable for Select {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.button.focus_handle(cx)
    }
}

impl Render for Select {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.button.clone()
    }
}
