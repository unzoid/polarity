//! The sheet with the name, the colours and the PIN of somebody who watches here.

use crate::avatar::avatar;
use crate::design::{TITLE, button, focus as ring, glass, heading};
use crate::faces::Carried;
use crate::form::{Note, answers, small, switch, telling};
use crate::steer::{reach, spot, walk};
use crate::store::Store;
use gpui::{
    App, BorderStyle, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, Role, SharedString, Task, Window,
    div, prelude::*, px,
};
use polarity_backend::ages::{Limit, STEPS};
use polarity_backend::household::{Viewer, avatars};
use polarity_backend::say;
use polarity_backend::words::t;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::mark::Mark;
use uiui::{
    Dialog, DialogAction, GlassButton, PresentationHost, PresentationResult, Segment, SegmentedControl, Sheet, Switch,
    TextField, TextFieldEvent, ValueChanged,
};

/// What a dialog tells when somebody is to go.
const DROP: &str = "drop viewer";

const SIZE: [f32; 2] = [472.0, 476.0];
const INSET: f32 = 24.0;
/// How much more there is with an age limit.
const AGES: f32 = 116.0;
const FACE: f32 = 72.0;
const COLOR: f32 = 27.0;
/// How wide the sheet is, how large the face is on it, and how far from its edges.
pub const HEAD: [f64; 3] = [SIZE[0] as f64, FACE as f64, INSET as f64];

pub struct Done;

pub struct Form {
    store: Entity<Store>,
    host: Entity<PresentationHost>,
    /// Who it is about, unless they are new.
    known: Option<Viewer>,
    avatar: &'static str,
    /// The same on its way from the page and back.
    carried: Option<Carried>,
    /// The ring around that one.
    chosen: Mark,
    focus: FocusHandle,
    name: Entity<TextField>,
    pin: Entity<TextField>,
    has_pin: bool,
    /// The age limit and whether titles without an age are hidden, if anybody knows ages.
    ages: Option<(Entity<SegmentedControl>, Entity<Switch>)>,
    told: Option<Note>,
    work: Option<Task<()>>,
    /// The button that was pressed for that.
    by: Option<Entity<GlassButton>>,
    save: Entity<GlassButton>,
    save_enabled: bool,
    avatar_ids: Vec<SharedString>,
    cancel: Entity<GlassButton>,
    drop: Entity<GlassButton>,
    open: Entity<GlassButton>,
}

impl EventEmitter<Done> for Form {}

impl Focusable for Form {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

impl Form {
    pub fn new(
        known: Option<Viewer>,
        carried: Option<Carried>,
        store: Entity<Store>,
        host: Entity<PresentationHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let taken: Vec<_> = store
            .read(cx)
            .household
            .iter()
            .flat_map(|household| &household.viewers)
            .map(|viewer| viewer.avatar)
            .collect();
        let free = avatars().map(|(id, _)| id).find(|id| !taken.contains(id)).unwrap_or("aurora");
        let name = cx.new(|cx| TextField::new(t("Name"), cx));
        name.update(cx, |name, cx| {
            name.set_text(known.as_ref().map(|viewer| viewer.name.clone()).unwrap_or_default(), cx)
        });
        let has_pin = known.as_ref().is_some_and(|viewer| viewer.has_pin);
        let pin = cx.new(|cx| {
            TextField::new(
                if has_pin { t("A PIN is set. Type another one") } else { t("No PIN. Type 4 digits to set one") },
                cx,
            )
            .secret()
        });
        for field in [&name, &pin] {
            cx.subscribe(field, |form, _, event: &TextFieldEvent, cx| match event {
                TextFieldEvent::Submitted => form.save(cx),
                TextFieldEvent::Cancelled => cx.emit(Done),
                TextFieldEvent::Changed => {
                    form.told = None;
                    cx.notify();
                }
            })
            .detach();
        }
        let ages = store.read(cx).backend.catalog.knows_ages().then(|| {
            let limit = known.as_ref().and_then(|viewer| viewer.limit);
            // Another device may know more ages. The nearest one here lets nothing more in.
            let now = limit.map_or(0, |limit| STEPS.iter().rposition(|age| *age <= limit.age).map_or(1, |at| at + 1));
            let names =
                std::iter::once(t("None").into()).chain(STEPS.iter().map(|age| SharedString::from(age.to_string())));
            let names: Vec<_> = names.map(Segment::new).collect();
            let age = cx.new(|cx| SegmentedControl::new(names, now, cx));
            let hides = switch(limit.is_none_or(|limit| limit.hides_unrated), t("Hide titles without an age"), cx);
            age.update(cx, |age, cx| age.set_accessibility_label(t("Age limit"), cx));
            cx.subscribe(&age, |_, _, _: &ValueChanged<usize>, cx| cx.notify()).detach();
            (age, hides)
        });
        cx.subscribe(&host, |form, _, result: &PresentationResult, cx| {
            if matches!(result, PresentationResult::Action(id) if id == DROP)
                && let Some(viewer) = &form.known
            {
                let work = form.store.read(cx).backend.clone().remove_viewer(viewer.id.clone());
                form.wait(form.drop.clone(), work, cx);
            }
        })
        .detach();
        Self {
            ages,
            carried,
            host,
            chosen: Mark::default(),
            avatar: known.as_ref().map_or(free, |viewer| viewer.avatar),
            focus: cx.focus_handle(),
            name,
            pin,
            has_pin,
            told: None,
            work: None,
            by: None,
            save: button(
                |cx| GlassButton::title(if known.is_some() { t("Save") } else { t("Add") }, cx).prominent(),
                window,
                cx,
                |form: &mut Self, _, cx| form.save(cx),
            ),
            save_enabled: true,
            avatar_ids: avatars().map(|(id, _)| SharedString::from(format!("avatar {id}"))).collect(),
            cancel: button(|cx| GlassButton::title(t("Cancel"), cx), window, cx, |_: &mut Self, _, cx| cx.emit(Done)),
            drop: button(
                |cx| GlassButton::title(t("Delete"), cx),
                window,
                cx,
                |form: &mut Self, window, cx| form.drop(window, cx),
            ),
            open: button(
                |cx| GlassButton::title(t("Remove PIN"), cx),
                window,
                cx,
                |form: &mut Self, _, cx| form.open(cx),
            ),
            store,
            known,
        }
    }

    pub fn sheet(view: Entity<Self>, cx: &App) -> Sheet {
        let focus = view.focus_handle(cx);
        let high = SIZE[1] + if view.read(cx).ages.is_some() { AGES } else { 0.0 };
        let zoom = view.read(cx).carried.as_ref().map(|carried| carried.zoom.clone());
        let sheet = Sheet::new(view, t("Profile")).size(gpui::size(px(SIZE[0]), px(high))).focus(focus);
        if let Some(zoom) = zoom { sheet.zoom(zoom) } else { sheet }
    }

    /// Closes the sheet if `work` went well, and says why if it did not. `by` is the button for it.
    fn wait(
        &mut self,
        by: Entity<GlassButton>,
        work: impl Future<Output = Result<(), String>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.work.is_some() {
            return;
        }
        let work = self.store.read(cx).backend.spawn(work);
        by.update(cx, |by, cx| by.set_busy(true, cx));
        (self.told, self.by) = (None, Some(by));
        self.work = Some(cx.spawn(async move |form, cx| {
            let answer = work.await;
            form.update(cx, |form, cx| {
                form.work = None;
                match answer {
                    Ok(Err(words)) => {
                        form.told = Some(Note::problem(words));
                        if let Some(by) = form.by.take() {
                            by.update(cx, |by, cx| by.set_busy(false, cx));
                        }
                    }
                    _ => cx.emit(Done),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let (name, pin) = (self.name.read(cx).text().trim().to_owned(), self.pin.read(cx).text().trim().to_owned());
        if name.is_empty() || self.work.is_some() {
            return;
        }
        if !pin.is_empty() && (pin.len() != 4 || !pin.bytes().all(|digit| digit.is_ascii_digit())) {
            self.told = Some(Note::problem(t("A PIN has 4 digits.")));
            return cx.notify();
        }
        let before = self.known.as_ref().and_then(|viewer| viewer.limit);
        let limit = match &self.ages {
            None => before,
            Some((age, hides)) => {
                let (at, hides_unrated) = (age.read(cx).selected_index(), hides.read(cx).is_on());
                at.checked_sub(1).map(|at| Limit { age: STEPS[at], hides_unrated })
            }
        };
        let (backend, avatar, known) = (self.store.read(cx).backend.clone(), self.avatar, self.known.clone());
        self.wait(
            self.save.clone(),
            async move {
                let id = match known {
                    None => backend.clone().add_viewer(name, avatar).await?,
                    Some(viewer) => {
                        if viewer.name != name || viewer.avatar != avatar {
                            backend.clone().change_viewer(viewer.id.clone(), name, avatar).await?;
                        }
                        viewer.id
                    }
                };
                if limit != before {
                    backend.clone().set_limit(id.clone(), limit).await?;
                }
                if pin.is_empty() { Ok(()) } else { backend.set_pin(id, Some(pin)).await }
            },
            cx,
        );
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        if let Some(viewer) = &self.known {
            let work = self.store.read(cx).backend.clone().set_pin(viewer.id.clone(), None);
            self.wait(self.open.clone(), work, cx);
        }
    }

    fn drop(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(viewer) = &self.known else { return };
        let dialog = Dialog {
            title: say!("Delete “{name}”?"; name = viewer.name).into(),
            message: say!("All that {} watched and kept goes, on every device.", viewer.name).into(),
            actions: vec![
                DialogAction::new("keep", t("Cancel")).cancels(),
                DialogAction::new(DROP, t("Delete")).destructive(),
            ],
            ..Dialog::default()
        };
        self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
    }

    fn ages(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let (age, hides) = self.ages.as_ref()?;
        let line = || div().h(px(32.0)).flex().items_center().justify_between().gap(px(16.0));
        let is_limited = age.read(cx).selected_index() > 0;
        // The control takes every arrow for itself, and only needs those to the sides.
        let on = walk(&self.focus, None);
        let choice = reach(age, window, cx).w(px(272.0)).capture_key_down(move |event, window, cx| {
            if matches!(event.keystroke.key.as_str(), "up" | "down") {
                on(event, window, cx);
            }
        });
        let own = self.known.as_ref().map(|viewer| &viewer.id);
        let is_open = self.store.read(cx).household.as_ref().is_some_and(|household| {
            household.viewers.iter().any(|viewer| Some(&viewer.id) != own && viewer.limit.is_none() && !viewer.has_pin)
        });
        let about = match (is_limited, is_open) {
            (false, _) => t("Hides what TMDB says is for older viewers."),
            (_, true) => t("Give the profiles without a limit a PIN, or anybody can open those."),
            _ => t("Only a profile without a limit can change this."),
        };
        let below = is_limited
            .then(|| ("hides", line().w_full().child(t("Hide titles without an age")).child(reach(hides, window, cx))));
        Some(
            div()
                .h(px(AGES - 18.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .text_size(px(15.0))
                .child(line().child(t("Age limit")).child(choice))
                .child(telling("about", Some(about), 0.0, window, cx))
                .child(flow("below").way(0.0, -8.0).items(below)),
        )
    }

    fn colors(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let ring = ring(window, cx);
        let light = ring.opacity(0.5);
        let around = self.chosen.view(move |place: Bounds<gpui::Pixels>, light, window, _| {
            // The place is what the border is around.
            let place = place.dilate(px(2.0));
            window.paint_quad(gpui::quad(
                place,
                place.size.height / 2.0,
                gpui::transparent_black(),
                px(2.0),
                ring.opacity(light),
                BorderStyle::Solid,
            ));
        });
        let all = avatars().zip(self.avatar_ids.iter()).map(|((id, _), own)| {
            let (focus, place) = spot(own, window, cx);
            div()
                .id(own.clone())
                .role(Role::RadioButton)
                .aria_label(id)
                .track_focus(&focus)
                .relative()
                .p(px(3.0))
                .rounded_full()
                .border_2()
                .focus_visible(move |style| style.border_color(light))
                .children((id == self.avatar).then(|| self.chosen.place()))
                .child(place)
                .child(avatar(id, COLOR))
                .on_click(cx.listener(move |form, _, _, cx| {
                    form.avatar = id;
                    cx.notify();
                }))
        });
        div().relative().flex().flex_wrap().gap(px(1.0)).child(around).children(all)
    }
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let can_save = !self.name.read(cx).text().trim().is_empty();
        if self.save_enabled != can_save {
            self.save_enabled = can_save;
            self.save.update(cx, |save, cx| save.set_enabled(can_save, cx));
        }
        let title = if self.known.is_some() { t("Edit Profile") } else { t("New Profile") };
        let mut is_on_its_way = false;
        if let Some(carried) = &mut self.carried {
            carried.show(self.avatar, window, cx);
            is_on_its_way = carried.zoom.is_seen();
        }
        let face = flow("face").flex_none().size(px(FACE)).keeps_size().item(self.avatar, avatar(self.avatar, FACE));
        let head = div()
            .flex()
            .items_center()
            .gap(px(18.0))
            .child(div().when(is_on_its_way, |view| view.invisible()).child(face))
            .child(heading(title, TITLE, DynamicColor::LABEL, window));
        let note = t("Whoever opens this profile is asked for it. It keeps nobody out who can open this account.");
        let pin = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(reach(&self.pin, window, cx).flex_1())
                    .when(self.has_pin, |view| view.child(glass(&self.open, window, cx))),
            )
            .child(small(note, window, cx));
        let has_others = self.store.read(cx).household.as_ref().is_some_and(|household| household.viewers.len() > 1);
        let last = div()
            .flex()
            .justify_between()
            .child(div().when(self.known.is_some() && has_others, |view| view.child(glass(&self.drop, window, cx))))
            .child(answers([
                ("cancel", reach(&self.cancel, window, cx).into_any_element()),
                ("save", glass(&self.save, window, cx).into_any_element()),
            ]));
        div()
            .track_focus(&self.focus)
            .on_key_down(walk(&self.focus, None))
            .size_full()
            .p(px(INSET))
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(head)
            .child(self.colors(window, cx))
            .child(reach(&self.name, window, cx))
            .child(pin)
            .children(self.ages(window, cx))
            .child(div().flex_1().child(telling("told", self.told.clone(), 0.0, window, cx)))
            .child(last)
    }
}
