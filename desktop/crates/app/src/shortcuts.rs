//! The part of the settings where the keys can be changed.

use crate::caps;
use crate::design::color;
use crate::form::{LINE, Note, Piece, controls, headed_row, row, section};
use crate::keys::{self, Act, Group, MOST};
use crate::pad;
use crate::settings::Settings;
use crate::steer::{reach, spot};
use crate::store::Store;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, FontWeight, KeyDownEvent, MouseButton, Role, SharedString, Window, div,
    prelude::*, px,
};
use polarity_backend::say;
use polarity_backend::words::t;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::letters::morph;
use uiui::{GlassButton, GlassButtonSize, PresentationHost, Select, SelectOption, Theme, ValueChanged};

/// On pages, and in films.
// In every language.
pub const CONTROLLER: [&str; 2] = ["Controller", "Controller while watching"];

/// A key somebody is about to press, and what is said about the last one.
#[derive(Default)]
pub struct Asked {
    waiting: Option<(Act, usize)>,
    told: Option<(Act, Note)>,
    /// The one that is held down with the mouse.
    pressed: Option<(Act, usize)>,
}

fn change<T>(settings: &Settings, change: impl FnOnce(&mut keys::Changed) -> T, cx: &Context<Settings>) -> Option<T> {
    let mut answer = None;
    settings.store.read(cx).backend.remember(|memory| answer = Some(change(&mut memory.keys)));
    answer
}

pub fn reset(settings: &mut Settings, cx: &mut Context<Settings>) {
    change(settings, |changed| changed.clear(), cx);
    settings.store.read(cx).backend.remember(|memory| memory.buttons.clear());
    show_buttons(settings, cx);
    settings.shortcuts = Asked::default();
    cx.notify();
}

/// What can be chosen for each button of a controller.
pub fn buttons(
    store: &Entity<Store>,
    host: &Entity<PresentationHost>,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> [Vec<Entity<Select>>; 2] {
    let changed = store.read(cx).backend.memory().buttons;
    [false, true].map(|in_film| {
        let selects = pad::WORK.map(|(button, _)| {
            let works = pad::WORK.map(|(other, work)| SelectOption::new(other.as_str(), t(work[usize::from(in_film)])));
            let now = pad::meant(button, in_film, &changed).as_str();
            let label = say!("What {} does", button.name(pad::Make::last(cx)));
            let select = cx.new(|cx| {
                Select::new(host.clone(), label, works, window, cx).size(GlassButtonSize::Small, cx).select(now, cx)
            });
            cx.subscribe(&select, move |settings, _, ValueChanged(id): &ValueChanged<SharedString>, cx| {
                let Some((work, _)) = pad::WORK.iter().find(|(other, _)| other.as_str() == id.as_ref()) else { return };
                settings
                    .store
                    .read(cx)
                    .backend
                    .remember(|memory| pad::give(button, *work, in_film, &mut memory.buttons));
                show_buttons(settings, cx);
            })
            .detach();
            select
        });
        selects.into()
    })
}

/// Two of them change at once.
fn show_buttons(settings: &Settings, cx: &mut Context<Settings>) {
    let changed = settings.store.read(cx).backend.memory().buttons;
    for (selects, in_film) in settings.buttons.iter().zip([false, true]) {
        for (select, (button, _)) in selects.iter().zip(pad::WORK) {
            let now = pad::meant(button, in_film, &changed).as_str();
            select.update(cx, |select, cx| select.set_selected(Some(SharedString::new_static(now)), cx));
        }
    }
    cx.notify();
}

fn ask(settings: &mut Settings, act: Act, index: usize, cx: &mut Context<Settings>) {
    settings.shortcuts = Asked { waiting: Some((act, index)), ..Asked::default() };
    cx.notify();
}

fn let_go(settings: &mut Settings, cx: &mut Context<Settings>) {
    if settings.shortcuts.pressed.take().is_some() {
        cx.notify();
    }
}

/// Hears the key that was waited for.
fn hear(settings: &mut Settings, event: &KeyDownEvent, cx: &mut Context<Settings>) {
    let Some((act, index)) = settings.shortcuts.waiting else { return };
    cx.stop_propagation();
    cx.notify();
    let stroke = keys::stroke(&event.keystroke);
    let mut told = None;
    match stroke.as_str() {
        "escape" => {}
        "backspace" | "delete" => {
            change(settings, |changed| keys::take(act, index, changed), cx);
        }
        taken if keys::is_taken(taken, act.group()) => {
            let words = say!("{} always does the same. Press another key.", keys::name(taken));
            settings.shortcuts.told = Some((act, words.into()));
            return;
        }
        _ => {
            let name = keys::name(&stroke);
            let before = change(settings, |changed| keys::give(act, index, stroke, changed), cx).flatten();
            told = before.map(|before| (act, say!("{name} was “{}” before.", before.label(); name = name).into()));
        }
    }
    settings.shortcuts = Asked { told, ..Asked::default() };
}

/// A shortcut that can be clicked to change it, or an empty place for one more.
fn key(
    act: Act,
    index: usize,
    stroke: Option<&String>,
    settings: &Settings,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> impl IntoElement + use<> {
    let id = SharedString::from(format!("key {} {index}", act.label()));
    let (focus, place) = spot(&id, window, cx);
    let waits = settings.shortcuts.waiting == Some((act, index)) && focus.is_focused(window);
    let is_pressed = settings.shortcuts.pressed == Some((act, index));
    let pressed = caps::pressed(format!("{id} pressed").into(), is_pressed, window, cx);
    let (tint, focus_ring) = (color(cx.global::<Theme>().tint, window, cx), crate::design::focus(window, cx));
    let [top, touched, label, secondary] =
        [caps::TOP, caps::TOUCHED, DynamicColor::LABEL, DynamicColor::SECONDARY_LABEL]
            .map(|shade| color(shade, window, cx));
    let spoken = match stroke {
        Some(stroke) => format!("{}, {}", act.label(), keys::name(stroke)),
        None => say!("Another key for {}", act.label()),
    };
    let is_more = stroke.is_none() && !waits;
    let written = match stroke {
        _ if waits => vec![t("Press a key").to_owned()],
        Some(stroke) => keys::caps(stroke),
        None => vec!["+".to_owned()],
    };
    // One key turns into another one, and several of them come and go as a whole.
    let whole = SharedString::from(if written.len() == 1 { "one".to_owned() } else { written.join(" ") });
    let caps = written.into_iter().enumerate().map(|(at, words)| {
        caps::key(at, pressed, window, cx)
            .text_size(px(13.0))
            .line_height(px(18.0))
            .font_weight(FontWeight::MEDIUM)
            .overflow_hidden()
            .map(|view| match waits {
                true => view.bg(tint).text_color(gpui::white()),
                false => view
                    .bg(top)
                    .text_color(if is_more { secondary } else { label })
                    .group_hover(id.clone(), move |style| style.bg(touched)),
            })
            .child(morph("name", words).centered())
    });
    let caps = flow("caps").hugs(1.0).item(whole, div().flex().items_center().gap(px(4.0)).children(caps));
    // What is beside it moves with its edge, and is not drawn over. Their shadows are seen.
    let caps = div().mx(px(-4.0)).px(px(4.0)).my(px(-6.0)).py(px(6.0)).overflow_hidden().child(caps);
    let view = div()
        .id(id.clone())
        .group(id.clone())
        .fades()
        .role(Role::Button)
        .aria_label(spoken)
        .track_focus(&focus)
        .relative()
        // Room for the ring around it, which takes none beside the others.
        .border_2()
        .border_color(focus_ring.opacity(0.0))
        .p(px(2.0))
        .m(px(-4.0))
        .rounded(px(caps::RADIUS + 4.0))
        // The place for one more is only there when it is looked for.
        .when(is_more, |view| {
            view.opacity(0.0).group_hover(act.label(), |style| style.opacity(1.0)).focus(|style| style.opacity(1.0))
        })
        .focus_visible(move |style| style.border_color(focus_ring))
        .child(place)
        .child(caps)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |settings, _, _, cx| {
                settings.shortcuts.pressed = Some((act, index));
                cx.notify();
            }),
        )
        .on_mouse_up(MouseButton::Left, cx.listener(|settings, _, _, cx| let_go(settings, cx)))
        .on_mouse_up_out(MouseButton::Left, cx.listener(|settings, _, _, cx| let_go(settings, cx)))
        .on_key_down(cx.listener(move |settings, event: &KeyDownEvent, _, cx| {
            if settings.shortcuts.waiting != Some((act, index)) {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") && !event.keystroke.modifiers.modified() {
                    ask(settings, act, index, cx);
                    cx.stop_propagation();
                }
            } else if event.is_held {
                cx.stop_propagation();
            } else {
                hear(settings, event, cx);
            }
        }))
        // A key clicks as it is let go, which would ask again right after Space was the answer.
        .on_click(cx.listener(move |settings, event: &ClickEvent, _, cx| {
            if !matches!(event, ClickEvent::Keyboard(_)) {
                ask(settings, act, index, cx);
            }
        }));
    // Ctrl is on the left in every language.
    gpui::left_to_right(view)
}

/// Buttons at the start of a row, and what they are called.
fn head(signs: impl IntoIterator<Item = AnyElement>, words: Option<&'static str>) -> AnyElement {
    let words = words.map(|words| div().min_w_0().truncate().line_height(px(LINE)).child(words));
    div().flex().items_center().gap(px(12.0)).children(signs).children(words).into_any_element()
}

pub fn view(
    settings: &Settings,
    again: &Entity<GlassButton>,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Vec<Piece> {
    let changed = settings.store.read(cx).backend.memory().keys;
    let mut cards = Vec::new();
    for (group, heading) in [(Group::Player, t("While watching")), (Group::App, t("Everywhere else"))] {
        let rows: Vec<_> = Act::ALL
            .iter()
            .filter(|act| act.group() == group)
            .map(|act| {
                let own = keys::of(*act, &changed);
                let places = (own.len() + 1).min(MOST);
                // The first one is at the end, in line with those of the other rows. A new one comes where the empty
                // place was, and nothing else moves.
                let all: Vec<_> = (0..places)
                    .rev()
                    .map(|index| (index, key(*act, index, own.get(index), settings, window, cx)))
                    .collect();
                let told =
                    settings.shortcuts.told.as_ref().filter(|(about, _)| about == act).map(|(_, words)| words.clone());
                row(act.label(), told, Some(controls(all)), window, cx).with(|row| div().group(act.label()).child(row))
            })
            .collect();
        let note = (group == Group::Player)
            .then(|| t("Click a key to change it. Backspace takes it away, Escape leaves it.").into());
        cards.push(section(heading, rows, note, window, cx));
    }
    let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
    let make = pad::Make::last(cx);
    let ways = [t("Go around"), t("Skip, or go to the controls")];
    let notes = [Some(t("A button that takes over what another one does gives it its own work.").into()), None];
    for (((heading, selects), way), note) in CONTROLLER.map(t).into_iter().zip(&settings.buttons).zip(ways).zip(notes) {
        let way = div().text_color(secondary).child(way).into_any_element();
        let directions = t("Directions or left stick");
        let signs = [caps::button(pad::Button::Up, make, window, cx), caps::stick()];
        let mut rows = vec![headed_row(directions, head(signs, Some(directions)), None, Some(way), window, cx)];
        for (select, (button, _)) in selects.iter().zip(pad::WORK) {
            let select = reach(select, window, cx).into_any_element();
            let sign = head([caps::button(button, make, window, cx)], button.word(make));
            rows.push(headed_row(button.name(make), sign, None, Some(select), window, cx).key(button.as_str()));
        }
        cards.push(section(heading, rows, note, window, cx));
    }
    if !changed.is_empty() || !settings.store.read(cx).backend.memory().buttons.is_empty() {
        let reset = reach(again, window, cx).into_any_element();
        let rows = [row(
            t("All shortcuts and buttons"),
            Some(t("As they were in the beginning").into()),
            Some(reset),
            window,
            cx,
        )];
        cards.push(section("", rows, None, window, cx));
    }
    cards
}
