//! What opens above the window's content. Mount one [`PresentationHost`] last in a container as large
//! as the window.

mod beside;
mod body;
mod dialog;
mod menu;
mod menu_list;
mod opening;
mod popover;
mod sheet;
mod sheet_layout;
mod tray;
mod zoom;

use crate::animation::{Animated, Spring};
use crate::colors::DynamicColor;
use crate::control::Environment;
use crate::glass::Appearance;
use crate::glass_button::GlassButton;
use crate::menu::{Menu, MenuPicture};
use crate::text_field::CONTEXT;
use beside::Placement;
use body::Body;
use dialog::DialogStage;
use gpui::{
    AnyElement, AnyView, Bounds, Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Role, ScrollEvent, SharedString, Window, canvas, div, prelude::*, px,
};
use menu::{MenuStage, Outcome};
use opening::{Origin, follow};
use popover::PopoverStage;
use sheet::{Felt, SheetStage};
use std::rc::Rc;
use std::time::Instant;
use tray::TrayStage;
use uiui_render::color::Color;
use uiui_render::geometry::{Point, Rect, Size, point, size};
use uiui_render::layer::Layer;
use uiui_render::paint;
pub use zoom::Zoom;
use zoom::ZoomStage;

/// Where something opens.
#[derive(Clone, Debug)]
pub enum Source {
    Pointer(gpui::Point<Pixels>),
    /// The button's glass turns into the glass of what opens.
    Button(Entity<GlassButton>),
}

impl From<gpui::Point<Pixels>> for Source {
    fn from(at: gpui::Point<Pixels>) -> Self {
        Self::Pointer(at)
    }
}

impl From<Entity<GlassButton>> for Source {
    fn from(button: Entity<GlassButton>) -> Self {
        Self::Button(button)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DialogAction {
    /// Told when the action is chosen.
    pub id: SharedString,
    pub label: SharedString,
    /// Stands before the label, such as the logo of a service.
    pub picture: Option<MenuPicture>,
    pub enabled: bool,
    pub destructive: bool,
    /// Drawn in the tint colour, and chosen with Enter.
    pub preferred: bool,
    /// Chosen with Escape. It comes first in a row and last in a stack.
    pub cancels: bool,
    /// The dialog goes on when it is chosen, usually as another one.
    pub keeps_open: bool,
}

impl DialogAction {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            picture: None,
            enabled: true,
            destructive: false,
            preferred: false,
            cancels: false,
            keeps_open: false,
        }
    }

    pub fn picture(mut self, picture: MenuPicture) -> Self {
        self.picture = Some(picture);
        self
    }

    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }

    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    pub fn preferred(mut self) -> Self {
        self.preferred = true;
        self
    }

    pub fn cancels(mut self) -> Self {
        self.cancels = true;
        self
    }

    pub fn keeps_open(mut self) -> Self {
        self.keeps_open = true;
        self
    }
}

/// A view between the words and the actions of a [`Dialog`], such as a text field.
#[derive(Clone, Debug, PartialEq)]
pub struct DialogContent {
    pub view: AnyView,
    pub height: Pixels,
    /// What hears of keys first, a part of the view.
    pub focus: Option<FocusHandle>,
}

impl DialogContent {
    pub fn new(view: impl Into<AnyView>, height: Pixels) -> Self {
        Self { view: view.into(), height, focus: None }
    }

    pub fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }
}

/// Title and message may be empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dialog {
    /// Stands above the title.
    pub picture: Option<MenuPicture>,
    pub title: SharedString,
    pub message: SharedString,
    pub actions: Vec<DialogAction>,
    pub content: Option<DialogContent>,
    /// For more than a question. The words are laid out as on a page then, with a larger title.
    pub width: Option<Pixels>,
}

/// The edge of a button something opens at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PopoverSide {
    /// Above or below, where there is more room.
    #[default]
    Auto,
    Top,
    Bottom,
    Left,
    Right,
}

/// Which parts of a button and of what opens beside it are in line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PopoverAlign {
    Start,
    #[default]
    Center,
    End,
}

/// A view on glass beside what it is about.
#[derive(Clone, Debug)]
pub struct Popover {
    pub content: AnyView,
    /// Told to assistive tools.
    pub label: SharedString,
    /// It is smaller when the window is.
    pub size: gpui::Size<Pixels>,
    placement: Option<Placement>,
}

impl Popover {
    pub fn new(content: impl Into<AnyView>, label: impl Into<SharedString>, size: gpui::Size<Pixels>) -> Self {
        Self { content: content.into(), label: label.into(), size, placement: None }
    }

    /// Leaves the button it comes from where it is, opens at this side of it and points at it with an
    /// arrow. Without this the button's glass becomes that of the popover. Another side is used
    /// when there is no room.
    pub fn beside(mut self, side: PopoverSide, align: PopoverAlign) -> Self {
        self.placement = Some(Placement { side, align, arrow: true, gap: beside::GAP });
        self
    }

    pub fn without_arrow(mut self) -> Self {
        if let Some(placement) = &mut self.placement {
            placement.arrow = false;
        }
        self
    }

    /// Stays this far from the button, for one that lies on a larger piece of glass.
    pub fn apart(mut self, gap: Pixels) -> Self {
        if let Some(placement) = &mut self.placement {
            placement.gap = f32::from(gap).into();
        }
        self
    }
}

/// A height a [`Sheet`] can have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Detent {
    /// A little more than half of what [`Self::Large`] has.
    Medium,
    /// All there is.
    Large,
    Height(Pixels),
}

/// A view that comes up from the bottom of the window, or out of something on the page.
#[derive(Clone, Debug)]
pub struct Sheet {
    pub content: AnyView,
    /// Told to assistive tools.
    pub label: SharedString,
    pub detents: Vec<Detent>,
    /// The detent it opens at, otherwise the smallest.
    pub selected: Option<Detent>,
    /// A bar at the top that shows it can be dragged. A click on it goes on to the next detent.
    pub grabber: bool,
    /// How large it is when it does not reach from side to side. The height counts only with a single
    /// detent. Without one it goes by the size of the screen.
    pub size: Option<gpui::Size<Pixels>>,
    /// Whether the user can send it away.
    pub dismissible: bool,
    /// What it grows out of, instead of coming up from the bottom. It stays at its largest detent then.
    pub zoom: Option<Zoom>,
    /// What hears of keys while nothing on it was chosen, a part of the content.
    pub focus: Option<FocusHandle>,
}

impl Sheet {
    pub fn new(content: impl Into<AnyView>, label: impl Into<SharedString>) -> Self {
        Self {
            content: content.into(),
            label: label.into(),
            detents: vec![Detent::Large],
            selected: None,
            grabber: false,
            size: None,
            dismissible: true,
            zoom: None,
            focus: None,
        }
    }

    pub fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    pub fn zoom(mut self, zoom: Zoom) -> Self {
        self.zoom = Some(zoom);
        self
    }

    pub fn detents(mut self, detents: impl IntoIterator<Item = Detent>) -> Self {
        self.detents = detents.into_iter().collect();
        self
    }

    pub fn selected(mut self, detent: Detent) -> Self {
        self.selected = Some(detent);
        self
    }

    pub fn grabber(mut self) -> Self {
        self.grabber = true;
        self
    }

    pub fn size(mut self, size: gpui::Size<Pixels>) -> Self {
        self.size = Some(size);
        self
    }

    pub fn stays(mut self) -> Self {
        self.dismissible = false;
        self
    }
}

/// A view on a card that is as high as the view wants to be, also while that changes.
#[derive(Clone, Debug)]
pub struct Tray {
    pub content: AnyView,
    /// Told to assistive tools.
    pub label: SharedString,
    pub width: Pixels,
    /// Whether the user can send it away.
    pub dismissible: bool,
    /// What hears of keys while nothing on it was chosen, a part of the content.
    pub focus: Option<FocusHandle>,
}

impl Tray {
    pub fn new(content: impl Into<AnyView>, label: impl Into<SharedString>, width: Pixels) -> Self {
        Self { content: content.into(), label: label.into(), width, dismissible: true, focus: None }
    }

    pub fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    pub fn stays(mut self) -> Self {
        self.dismissible = false;
        self
    }
}

#[derive(Clone, Debug)]
pub enum Presentation {
    Dialog(Dialog),
    Menu(Rc<Menu>),
    Popover(Popover),
    Sheet(Sheet),
    Tray(Tray),
}

#[derive(Clone, Debug, PartialEq)]
pub enum PresentationResult {
    /// The id of the menu item or dialog action that was chosen, told as it begins to close.
    Action(SharedString),
    /// It was closed without a choice. Popovers and sheets only ever tell this, as they begin to
    /// leave.
    Cancelled,
}

/// The window, and how much of its edges is covered by other things.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Container {
    size: Size,
    safe: Edges,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Edges {
    top: f64,
    right: f64,
    bottom: f64,
    left: f64,
}

impl Container {
    /// The place that is free and at least `inset` away from the edges.
    fn inside(self, inset: f64) -> Rect {
        let Edges { top, right, bottom, left } = self.safe;
        let [top, right, bottom, left] = [top, right, bottom, left].map(|edge| edge.max(inset));
        Rect::from_edges(left, top, (self.size.width - right).max(left), (self.size.height - bottom).max(top))
    }
}

fn dimming(appearance: Appearance) -> Color {
    Color::BLACK.with_alpha(if appearance == Appearance::Dark { 0.48 } else { 0.2 })
}

/// About the colour regular glass has over a plain window.
fn glass_ground(appearance: Appearance) -> Color {
    DynamicColor { light: Color::hex(0xf7f7f9), dark: Color::hex(0x202022) }.resolve(appearance)
}

enum Stage {
    Dialog(DialogStage),
    Menu(MenuStage),
    Popover(PopoverStage),
    Sheet(SheetStage),
    Tray(TrayStage),
    Zoom(ZoomStage),
}

impl Stage {
    fn layer(&self) -> &Layer {
        match self {
            Self::Dialog(stage) => stage.layer(),
            Self::Menu(stage) => stage.layer(),
            Self::Popover(stage) => stage.layer(),
            Self::Sheet(stage) => stage.layer(),
            Self::Tray(stage) => stage.layer(),
            Self::Zoom(stage) => stage.layer(),
        }
    }

    /// Tells it where the button it came from is.
    fn follow(&mut self, button: Rect, tint: Option<Color>) {
        match self {
            Self::Menu(stage) => stage.follow(button, tint),
            Self::Popover(stage) => stage.follow(button, tint),
            Self::Tray(stage) => stage.follow(button),
            Self::Dialog(_) | Self::Sheet(_) | Self::Zoom(_) => {}
        }
    }

    /// The app's view on it, and where it is when a press there is for the view.
    fn body(&self) -> Option<(&Body, Rect)> {
        match self {
            Self::Popover(stage) => Some((&stage.body, stage.frame())),
            Self::Sheet(stage) => Some((&stage.body, stage.frame())),
            Self::Tray(stage) => Some((&stage.body, stage.frame())),
            Self::Zoom(stage) => Some((&stage.body, stage.frame())),
            Self::Dialog(stage) => stage.body(),
            Self::Menu(_) => None,
        }
    }
}

struct Shown {
    /// Stays the same when something below it goes. What is on it is known by that.
    number: usize,
    presentation: Presentation,
    stage: Stage,
    button: Option<Entity<GlassButton>>,
    focus: FocusHandle,
    /// Those of a dialog's actions.
    actions: Vec<FocusHandle>,
    previous: Option<FocusHandle>,
    closing: bool,
    /// How opaque it still is after what it came from began to close as well.
    fade: Option<Animated>,
    /// It is drawn for the last time, and the button it came from can show itself again.
    gone: bool,
    /// Nothing was pressed since it came.
    fresh: bool,
    /// Hears when the button leaves the window.
    _leaves: Option<gpui::Subscription>,
    /// Where it goes instead of its button, since when it looks for that, and whether it found it.
    into: Option<(Rc<Landing>, f64, bool)>,
}

/// How long a tray waits for what it goes into to be in the window. Then it goes back into its button.
const LANDS: f64 = 0.25;

/// Where something in the window is, if it is there.
type Landing = dyn Fn(&Window, &gpui::App) -> Option<Rect>;

impl Shown {
    /// What has the focus until something else in it gets it.
    fn first_focus(&self) -> &FocusHandle {
        match &self.presentation {
            Presentation::Dialog(Dialog { content: Some(DialogContent { focus: Some(focus), .. }), .. })
            | Presentation::Sheet(Sheet { focus: Some(focus), .. })
            | Presentation::Tray(Tray { focus: Some(focus), .. }) => focus,
            _ => &self.focus,
        }
    }
}

pub struct PresentationHost {
    shown: Vec<Shown>,
    /// How many there were.
    count: usize,
    safe: Edges,
    epoch: Option<Instant>,
    advanced_at: f64,
    moving: bool,
    subscriptions: Option<[gpui::Subscription; 2]>,
}

impl EventEmitter<PresentationResult> for PresentationHost {}

fn to_point(at: gpui::Point<Pixels>) -> Point {
    point(f32::from(at.x).into(), f32::from(at.y).into())
}

fn over(frame: Rect) -> gpui::Div {
    let side = |value: f64| px(value as f32);
    div()
        .absolute()
        .physical()
        .left(side(frame.min_x()))
        .top(side(frame.min_y()))
        .w(side(frame.size.width))
        .h(side(frame.size.height))
}

impl PresentationHost {
    pub fn new(_: &mut Context<Self>) -> Self {
        Self {
            shown: Vec::new(),
            count: 0,
            safe: Edges::default(),
            epoch: None,
            advanced_at: 0.0,
            moving: false,
            subscriptions: None,
        }
    }

    /// Keeps what opens away from edges with something else on them, such as a title bar the window
    /// draws itself.
    pub fn set_safe_area(&mut self, edges: gpui::Edges<Pixels>, cx: &mut Context<Self>) {
        let [top, right, bottom, left] =
            [edges.top, edges.right, edges.bottom, edges.left].map(|edge| f64::from(f32::from(edge)));
        let safe = Edges { top, right, bottom, left };
        if self.safe != safe {
            self.safe = safe;
            cx.notify();
        }
    }

    /// What is on top and has not begun to close.
    pub fn current(&self) -> Option<&Presentation> {
        self.shown.iter().rev().find(|shown| !shown.closing).map(|shown| &shown.presentation)
    }

    /// All that is open, the one on top last. What has begun to close is not.
    pub fn open(&self) -> impl DoubleEndedIterator<Item = &Presentation> {
        self.shown.iter().filter(|shown| !shown.closing).map(|shown| &shown.presentation)
    }

    /// Whether something moves or is still on its way out.
    pub fn is_animating(&self) -> bool {
        self.moving
    }

    fn now(&mut self, cx: &Context<Self>) -> f64 {
        let now = cx.background_executor().now();
        now.duration_since(*self.epoch.get_or_insert(now)).as_secs_f64()
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        if !self.moving {
            self.advanced_at = self.now(cx);
        }
        cx.notify();
    }

    fn push(
        &mut self,
        presentation: Presentation,
        stage: Stage,
        button: Option<Entity<GlassButton>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The press that asked for this may go on to move the focus to what it hit.
        window.prevent_default();
        let actions = match &presentation {
            Presentation::Dialog(dialog) => {
                dialog.actions.iter().map(|action| cx.focus_handle().tab_stop(action.enabled)).collect()
            }
            _ => Vec::new(),
        };
        let mark = button.as_ref().and_then(|button| button.read(cx).mark());
        let leaves = mark.map(|mark| cx.observe_release(&mark, |host, _, cx| host.wake(cx)));
        self.count += 1;
        let shown = Shown {
            number: self.count,
            _leaves: leaves,
            into: None,
            presentation,
            stage,
            button,
            focus: cx.focus_handle(),
            actions,
            previous: self.focus_below(window, cx),
            closing: false,
            fade: None,
            gone: false,
            fresh: true,
        };
        window.focus(shown.first_focus(), cx);
        self.shown.push(shown);
        self.wake(cx);
    }

    /// What has the focus, or gets it back from what is closing.
    fn focus_below(&self, window: &Window, cx: &gpui::App) -> Option<FocusHandle> {
        let closing = self.shown.iter().find(|shown| shown.closing && shown.focus.contains_focused(window, cx));
        closing.map_or_else(|| window.focused(cx), |shown| shown.previous.clone())
    }

    pub fn present_dialog(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        let stage = Stage::Dialog(DialogStage::new(&dialog));
        self.push(Presentation::Dialog(dialog), stage, None, window, cx);
    }

    /// Makes another dialog of the one that is open. The focus stays where it is when that is still there.
    pub fn turn_dialog(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.shown.iter_mut().rev().filter(|shown| !shown.closing);
        let Some(shown) = open.into_iter().find(|shown| matches!(shown.stage, Stage::Dialog(_))) else { return };
        let (Stage::Dialog(stage), Presentation::Dialog(before)) = (&mut shown.stage, &shown.presentation) else {
            return;
        };
        stage.turn(&dialog);
        let find = |action: &DialogAction| before.actions.iter().position(|other| other.id == action.id);
        let actions: Vec<_> = dialog
            .actions
            .iter()
            .map(|action| {
                let handle = find(action).map_or_else(|| cx.focus_handle(), |index| shown.actions[index].clone());
                handle.tab_stop(action.enabled)
            })
            .collect();
        let first = dialog.content.as_ref().and_then(|content| content.focus.clone());
        let stays = actions.iter().any(|action| action.is_focused(window))
            || first.as_ref().is_some_and(|first| first.contains_focused(window, cx));
        shown.actions = actions;
        shown.presentation = Presentation::Dialog(dialog);
        if !stays {
            window.focus(shown.first_focus(), cx);
        }
        self.wake(cx);
    }

    /// Shows a menu. When a press asks for it that still goes on, it goes on in the menu.
    pub fn present_menu(&mut self, menu: Menu, source: impl Into<Source>, window: &mut Window, cx: &mut Context<Self>) {
        let menu = Rc::new(menu);
        let (origin, button) = Self::leave(source.into(), cx);
        let held = button.as_ref().is_some_and(|button| button.read(cx).is_held());
        let returns = self.shown.iter_mut().find_map(|shown| match &mut shown.stage {
            Stage::Menu(stage) if shown.button.is_some() && shown.button == button => {
                stage.layer().set_opacity(1.0);
                shown.fade = None;
                Some((&mut shown.closing, &mut shown.gone, &mut shown.presentation, &shown.focus, stage))
            }
            _ => None,
        });
        if let Some((closing, gone, presentation, focus, stage)) = returns {
            stage.reopen(menu.clone(), origin, held);
            (*closing, *gone, *presentation) = (false, false, Presentation::Menu(menu));
            window.focus(focus, cx);
            return self.wake(cx);
        }
        let stage = Stage::Menu(MenuStage::new(menu.clone(), origin, held));
        self.push(Presentation::Menu(menu), stage, button, window, cx);
    }

    /// Takes the glass of a button.
    fn leave(source: Source, cx: &mut Context<Self>) -> (Origin, Option<Entity<GlassButton>>) {
        let (origin, button) = Self::origin(source, cx);
        if let Some(button) = &button {
            button.update(cx, |button, cx| button.lend(true, cx));
        }
        (origin, button)
    }

    fn origin(source: Source, cx: &Context<Self>) -> (Origin, Option<Entity<GlassButton>>) {
        match source {
            Source::Pointer(at) => (Origin::Pointer(to_point(at)), None),
            Source::Button(button) => {
                let shown = button.read(cx);
                let origin = Origin::Button {
                    frame: shown.frame(),
                    pressed: shown.pressed_frame(),
                    content: shown.content().clone(),
                    tint: shown.glass_tint(),
                    is_bare: shown.is_bare(),
                };
                (origin, Some(button))
            }
        }
    }

    pub fn present_popover(
        &mut self,
        popover: Popover,
        source: impl Into<Source>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (origin, button) = Self::origin(source.into(), cx);
        if let Some(button) = &button {
            button.update(cx, |button, cx| button.lend(popover.placement.is_none(), cx));
        }
        for shown in &mut self.shown {
            if let Stage::Popover(stage) = &mut shown.stage
                && shown.button.is_some()
                && shown.button == button
            {
                if !stage.reopen(&popover, &origin) {
                    shown.gone = true;
                    continue;
                }
                stage.layer().set_opacity(1.0);
                (shown.closing, shown.gone, shown.fade) = (false, false, None);
                shown.presentation = Presentation::Popover(popover);
                window.focus(&shown.focus, cx);
                return self.wake(cx);
            }
        }
        let stage = match (popover.placement, &origin) {
            (Some(placement), Origin::Button { frame, .. }) => PopoverStage::beside(&popover, *frame, placement),
            _ => PopoverStage::new(&popover, origin),
        };
        let stage = Stage::Popover(stage);
        self.push(Presentation::Popover(popover), stage, button, window, cx);
    }

    pub fn present_sheet(&mut self, sheet: Sheet, window: &mut Window, cx: &mut Context<Self>) {
        let mut stage = match sheet.zoom.clone() {
            Some(zoom) => {
                let nested = self.shown.iter().any(|shown| !shown.closing && matches!(shown.stage, Stage::Zoom(_)));
                Stage::Zoom(ZoomStage::new(&sheet, zoom, nested))
            }
            None => Stage::Sheet(SheetStage::new(&sheet)),
        };
        // One that is on its way back turns around as this one.
        for shown in &mut self.shown {
            shown.gone |= match (&mut stage, &mut shown.stage) {
                (Stage::Zoom(stage), Stage::Zoom(before)) => stage.take_over(before, cx),
                (Stage::Sheet(stage), Stage::Sheet(before)) => stage.take_over(before),
                _ => false,
            };
        }
        self.push(Presentation::Sheet(sheet), stage, None, window, cx);
    }

    /// Makes another sheet of the one that is open. It takes its size and what is on it where it is, and tells
    /// nothing of the one before.
    pub fn turn_sheet(&mut self, sheet: Sheet, window: &mut Window, cx: &mut Context<Self>) {
        if !self.shown.iter().any(|shown| !shown.closing && matches!(shown.stage, Stage::Sheet(_))) {
            return self.present_sheet(sheet, window, cx);
        }
        while self.active().is_some_and(|shown| !matches!(shown.stage, Stage::Sheet(_))) {
            self.close(None, cx);
        }
        let Some(shown) = self.active() else { return };
        if let Stage::Sheet(stage) = &mut shown.stage {
            stage.turn(&sheet);
        }
        shown.presentation = Presentation::Sheet(sheet);
        window.focus(shown.first_focus(), cx);
        self.wake(cx);
    }

    /// Shows a card that grows out of `button`, or in its place when there is none.
    pub fn present_tray(
        &mut self,
        tray: Tray,
        button: Option<Entity<GlassButton>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // One that goes back into the same button turns around as this one.
        let mut before = None;
        for shown in &mut self.shown {
            if let Stage::Tray(stage) = &shown.stage
                && button.is_some()
                && shown.button == button
            {
                before = Some(stage.way());
                shown.gone = true;
            }
        }
        let home = button.as_ref().map(|button| {
            button.update(cx, |button, cx| button.lend(true, cx));
            let button = button.read(cx);
            (button.frame(), button.content().clone(), button.tint())
        });
        let stage = Stage::Tray(TrayStage::new(&tray, home, before));
        self.push(Presentation::Tray(tray), stage, button, window, cx);
    }

    /// Makes a card of the sheet that is open, where it is.
    pub fn turn_to_tray(&mut self, tray: Tray, window: &mut Window, cx: &mut Context<Self>) {
        while self.active().is_some_and(|shown| matches!(shown.stage, Stage::Menu(_) | Stage::Popover(_))) {
            self.close(None, cx);
        }
        let shown = self.active();
        let before = shown.as_ref().and_then(|shown| match &shown.stage {
            Stage::Sheet(stage) => stage.hand_over(),
            _ => None,
        });
        let (Some(shown), Some(before)) = (shown, before) else {
            self.close(None, cx);
            return self.present_tray(tray, None, window, cx);
        };
        shown.stage = Stage::Tray(TrayStage::turned(&tray, before));
        (shown.presentation, shown.fresh) = (Presentation::Tray(tray), true);
        window.focus(shown.first_focus(), cx);
        self.wake(cx);
    }

    /// Shows other items in the menu that is open.
    pub fn update_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        let menu = Rc::new(menu);
        let open =
            self.shown.iter_mut().rev().filter(|shown| !shown.closing).find_map(|shown| match &mut shown.stage {
                Stage::Menu(stage) => Some((stage, &mut shown.presentation)),
                _ => None,
            });
        if let Some((stage, presentation)) = open {
            stage.replace(menu.clone());
            *presentation = Presentation::Menu(menu);
            self.wake(cx);
        }
    }

    /// Moves the popover that is open beside a button to another side of it, or gives it another size.
    pub fn update_popover(&mut self, popover: Popover, cx: &mut Context<Self>) {
        let open =
            self.shown.iter_mut().rev().filter(|shown| !shown.closing).find_map(|shown| match &mut shown.stage {
                Stage::Popover(stage) => Some((stage, &mut shown.presentation)),
                _ => None,
            });
        if let Some((stage, presentation)) = open {
            stage.move_to(&popover);
            *presentation = Presentation::Popover(popover);
            self.wake(cx);
        }
    }

    /// Closes what is on top.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.close(None, cx);
    }

    /// Closes the tray in front into something else than its button, such as what was made with it. `place` tells
    /// where that is in the window. The tray goes back into its button while that is not known.
    pub fn dismiss_into(&mut self, place: impl Fn(&Window, &gpui::App) -> Option<Rect> + 'static, cx: &mut Context<Self>) {
        let now = self.now(cx);
        if let Some(shown) = self.active().filter(|shown| matches!(shown.stage, Stage::Tray(_))) {
            shown.into = Some((Rc::new(place), now, false));
        }
        self.close(None, cx);
    }

    /// Has what came out of a button go where it is, for a page that slides away with the button. Going back into
    /// it would be seen over the page that comes.
    pub fn let_go(&mut self, cx: &mut Context<Self>) {
        for shown in &mut self.shown {
            if !matches!(shown.stage, Stage::Menu(_) | Stage::Popover(_)) {
                continue;
            }
            let Some(button) = shown.button.take() else { continue };
            button.update(cx, |button, cx| button.lend(false, cx));
            shown.fade.get_or_insert(Animated::at(1.0)).target = 0.0;
            if !std::mem::replace(&mut shown.closing, true) {
                cx.emit(PresentationResult::Cancelled);
            }
        }
        self.wake(cx);
    }

    /// Ends what is on its way back into a button at once, for a page that comes over this one. How it looked is part
    /// of the page that goes, and it would be there a second time on the next one.
    pub fn end_closing(&mut self, cx: &mut Context<Self>) {
        for shown in &mut self.shown {
            if !shown.closing || !matches!(shown.stage, Stage::Menu(_) | Stage::Popover(_)) {
                continue;
            }
            shown.gone = true;
            if let Some(button) = shown.button.take() {
                button.update(cx, |button, cx| button.lend(false, cx));
            }
        }
        self.wake(cx);
    }

    /// Closes the sheets that came out of something on the page, for another page that comes. They go where they
    /// are, also when they were on their way back already.
    pub fn let_go_of_sheets(&mut self, cx: &mut Context<Self>) {
        for shown in &mut self.shown {
            let Stage::Zoom(stage) = &mut shown.stage else { continue };
            stage.let_go(cx);
            if !std::mem::replace(&mut shown.closing, true) {
                cx.emit(PresentationResult::Cancelled);
            }
        }
        self.wake(cx);
    }

    fn close(&mut self, chosen: Option<SharedString>, cx: &mut Context<Self>) {
        let Some(front) = self.front() else { return };
        for above in &mut self.shown[front + 1..] {
            above.fade.get_or_insert(Animated::at(1.0)).target = 0.0;
        }
        let shown = &mut self.shown[front];
        shown.closing = true;
        // With reduced motion a menu fades where it is, so its button is there again below it.
        if cx.reduce_motion()
            && matches!(shown.stage, Stage::Menu(_) | Stage::Popover(_))
            && let Some(button) = shown.button.take()
        {
            button.update(cx, |button, cx| button.lend(false, cx));
        }
        if let Some(button) = &shown.button {
            button.update(cx, |button, cx| button.brighten(cx));
        }
        match &mut shown.stage {
            // It tells at once, so that what it was about changes while it goes.
            Stage::Dialog(stage) => {
                stage.close();
                cx.emit(chosen.map_or(PresentationResult::Cancelled, PresentationResult::Action));
            }
            Stage::Menu(stage) => {
                stage.close();
                cx.emit(chosen.map_or(PresentationResult::Cancelled, PresentationResult::Action));
            }
            Stage::Popover(stage) => {
                stage.close();
                cx.emit(PresentationResult::Cancelled);
            }
            Stage::Sheet(stage) => {
                stage.close();
                cx.emit(PresentationResult::Cancelled);
            }
            Stage::Tray(stage) => {
                stage.close();
                cx.emit(PresentationResult::Cancelled);
            }
            Stage::Zoom(stage) => {
                stage.close();
                cx.emit(PresentationResult::Cancelled);
            }
        }
        self.wake(cx);
    }

    fn is_in_body(&self, at: Point) -> bool {
        let body = self.front().and_then(|front| self.shown[front].stage.body());
        body.is_some_and(|(_, frame)| frame.contains(at))
    }

    fn active(&mut self) -> Option<&mut Shown> {
        self.front().map(|front| &mut self.shown[front])
    }

    /// The one that hears of the mouse and of keys. What is closing above it does not count any more.
    fn front(&self) -> Option<usize> {
        self.shown.iter().rposition(|shown| !shown.closing)
    }

    fn finish(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        match outcome {
            Outcome::Nothing => self.wake(cx),
            Outcome::Dismissed => self.close(None, cx),
            Outcome::Chosen { id, keeps_open: false } => self.close(Some(id), cx),
            Outcome::Chosen { id, .. } => {
                cx.emit(PresentationResult::Action(id));
                self.wake(cx);
            }
        }
    }

    /// Whether a press goes on with clicks that began before what is open now. The second one of a double click on a
    /// button is still about the button, not about what came out of it and lies under the pointer now.
    fn is_about_before(&mut self, clicks: usize) -> bool {
        self.active().is_some_and(|shown| {
            shown.fresh &= clicks > 1;
            shown.fresh
        })
    }

    /// Returns whether nothing else may hear of it.
    fn pointer(&mut self, event: Pointer, cx: &mut Context<Self>) -> bool {
        let now = self.now(cx);
        let Some(shown) = self.active() else { return false };
        match &mut shown.stage {
            Stage::Popover(stage) => {
                let taken = match event {
                    Pointer::Down(at) => stage.press(at),
                    Pointer::Move(..) => false,
                    Pointer::Up(at) => {
                        if stage.release(at) {
                            self.close(None, cx);
                        }
                        false
                    }
                };
                return taken;
            }
            Stage::Tray(stage) => {
                return match event {
                    Pointer::Down(at) => stage.press(at),
                    Pointer::Move(..) => false,
                    Pointer::Up(at) => {
                        if stage.release(at) {
                            self.close(None, cx);
                        }
                        false
                    }
                };
            }
            Stage::Zoom(stage) => {
                return match event {
                    Pointer::Down(at) => stage.press(at),
                    Pointer::Move(..) => false,
                    Pointer::Up(at) => {
                        if stage.release(at) {
                            self.close(None, cx);
                        }
                        false
                    }
                };
            }
            Stage::Sheet(stage) => {
                let held = stage.is_held();
                let felt = match event {
                    Pointer::Down(at) => stage.press(at, now),
                    Pointer::Move(at, pressed) => {
                        stage.move_to(at, pressed, now);
                        Felt::Nothing
                    }
                    Pointer::Up(at) => stage.release(at),
                };
                if felt == Felt::Dismissed {
                    self.close(None, cx);
                } else if held {
                    self.wake(cx);
                }
                return felt == Felt::Taken && matches!(event, Pointer::Down(_));
            }
            Stage::Menu(stage) => {
                let (outcome, wake) = match event {
                    Pointer::Down(at) => {
                        stage.press(at);
                        (Outcome::Nothing, true)
                    }
                    Pointer::Move(at, pressed) => stage.move_to(at, pressed),
                    Pointer::Up(at) => (stage.release(at), true),
                };
                match outcome {
                    Outcome::Nothing if wake => self.wake(cx),
                    Outcome::Nothing => {}
                    other => self.finish(other, cx),
                }
            }
            Stage::Dialog(stage) => {
                let (chosen, wake) = match event {
                    Pointer::Down(at) => {
                        if stage.body().is_some_and(|(_, frame)| frame.contains(at)) {
                            return false;
                        }
                        stage.press(at);
                        (None, true)
                    }
                    Pointer::Move(at, pressed) => (None, stage.move_to(at, pressed)),
                    Pointer::Up(at) => (stage.release(at), true),
                };
                if let Some(id) = chosen {
                    self.choose(id, cx);
                } else if wake {
                    self.wake(cx);
                }
            }
        }
        matches!(event, Pointer::Down(_))
    }

    /// Does what an action of the dialog in front does.
    fn choose(&mut self, id: SharedString, cx: &mut Context<Self>) {
        let keeps_open = match self.current() {
            Some(Presentation::Dialog(dialog)) => {
                dialog.actions.iter().any(|action| action.id == id && action.keeps_open)
            }
            _ => false,
        };
        self.finish(Outcome::Chosen { id, keeps_open }, cx);
    }

    /// Keys a dialog hears of before a text field on it does.
    fn key_before(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.active() else { return };
        let is_written = matches!(&shown.presentation, Presentation::Dialog(Dialog { content: Some(_), .. }))
            && !shown.actions.iter().any(|action| action.is_focused(window));
        let modifiers = event.keystroke.modifiers;
        if is_written
            && matches!(event.keystroke.key.as_str(), "enter" | "escape" | "tab")
            && !(modifiers.control || modifiers.alt || modifiers.platform)
        {
            self.key(event, window, cx);
        }
    }

    /// A press on a view that nothing in it wanted.
    fn press_body(&mut self, at: Point, cx: &mut Context<Self>) {
        let now = self.now(cx);
        if let Some(Shown { stage: Stage::Sheet(stage), .. }) = self.active()
            && stage.frame().contains(at)
        {
            stage.press_body(at, now);
        }
    }

    /// Moves the focus on, but not out of what is on top.
    fn move_focus(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        const ENOUGH: usize = 1000;
        let Some((inside, first)) = self.active().map(|shown| (shown.focus.clone(), shown.first_focus().clone()))
        else {
            return;
        };
        for _ in 0..ENOUGH {
            if back {
                window.focus_prev(cx)
            } else {
                window.focus_next(cx)
            }
            if inside.contains_focused(window, cx) {
                return;
            }
        }
        window.focus(&first, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let Some(shown) = self.active() else { return };
        match &mut shown.stage {
            Stage::Menu(stage) => {
                if let Some(outcome) = stage.key(key) {
                    self.finish(outcome, cx);
                }
            }
            Stage::Popover(_) | Stage::Sheet(_) | Stage::Tray(_) | Stage::Zoom(_) => match key {
                "escape" => {
                    let stays = match &shown.presentation {
                        Presentation::Sheet(sheet) => !sheet.dismissible,
                        Presentation::Tray(tray) => !tray.dismissible,
                        _ => false,
                    };
                    if !stays {
                        self.close(None, cx);
                    }
                }
                "tab" => self.move_focus(event.keystroke.modifiers.shift, window, cx),
                // GPUI only makes text of a press that nobody stopped.
                _ if takes_text(window) => return,
                _ => {}
            },
            Stage::Dialog(stage) => {
                let Presentation::Dialog(dialog) = &shown.presentation else { return };
                let actions = &dialog.actions;
                // As they are seen, and not as they were named.
                let seen = stage.actions().filter(|(action, _)| action.enabled);
                let open: Vec<_> =
                    seen.filter_map(|(seen, _)| actions.iter().position(|action| action.id == seen.id)).collect();
                let focused = shown.actions.iter().position(|focus| focus.is_focused(window));
                let first = dialog.content.as_ref().and_then(|content| content.focus.clone());
                match key {
                    "tab" if first.is_some() => {
                        // Around through the view and the actions.
                        let mut stops: Vec<_> = first.into_iter().collect();
                        stops.extend(open.iter().map(|&index| shown.actions[index].clone()));
                        let at = stops.iter().position(|stop| stop.contains_focused(window, cx)).unwrap_or(0);
                        let by = if event.keystroke.modifiers.shift { stops.len() - 1 } else { 1 };
                        window.focus(&stops[(at + by) % stops.len()], cx);
                    }
                    _ if focused.is_none() && takes_text(window) && !matches!(key, "enter" | "escape") => return,
                    "tab" | "left" | "right" | "up" | "down" => {
                        let back = matches!(key, "left" | "up") || event.keystroke.modifiers.shift;
                        if !open.is_empty() {
                            let at = focused.and_then(|index| open.iter().position(|&other| other == index));
                            let next = match (at, back) {
                                (None, false) => 0,
                                (None, true) => open.len() - 1,
                                (Some(at), false) => (at + 1) % open.len(),
                                (Some(at), true) => (at + open.len() - 1) % open.len(),
                            };
                            let focus = shown.actions[open[next]].clone();
                            window.focus(&focus, cx);
                        }
                    }
                    "enter" | "space" => {
                        let preferred =
                            || actions.iter().position(|action| action.preferred).filter(|_| key == "enter");
                        if let Some(action) =
                            focused.or_else(preferred).map(|index| &actions[index]).filter(|action| action.enabled)
                        {
                            let id = action.id.clone();
                            self.choose(id, cx);
                        }
                    }
                    "escape" => {
                        let id = actions.iter().find(|action| action.cancels).map(|action| action.id.clone());
                        self.close(id, cx);
                    }
                    _ => {}
                }
            }
        }
        // Nothing below hears of other keys while something is open.
        cx.stop_propagation();
    }

    fn advance(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Environment {
        let environment = Environment::of(window, cx);
        self.shown.retain(|shown| !shown.gone);
        let now = self.now(cx);
        let time = (now - std::mem::replace(&mut self.advanced_at, now)).clamp(0.0, 0.1);
        let viewport = window.viewport_size();
        let container = Container {
            size: size(f32::from(viewport.width).into(), f32::from(viewport.height).into()),
            safe: self.safe,
        };
        let screen = window.display(cx).map_or(container.size, |display| {
            let side = display.bounds().size;
            size(f32::from(side.width).into(), f32::from(side.height).into())
        });
        self.moving = false;
        // What came out of a button goes with it, also when it was closing already.
        for shown in &mut self.shown {
            if shown.button.as_ref().is_none_or(|button| !button.read(cx).has_left()) {
                continue;
            }
            // Only this one can do without its button.
            if let Stage::Tray(stage) = &mut shown.stage {
                stage.lose_home();
                if let Some(button) = shown.button.take() {
                    button.update(cx, |button, cx| button.lend(false, cx));
                }
                continue;
            }
            if std::mem::replace(&mut shown.closing, true) {
                if shown.fade.is_none() {
                    shown.gone = true;
                    // The button may come back, and has its glass again by then.
                    if let Some(button) = &shown.button {
                        button.update(cx, |button, cx| button.lend(false, cx));
                    }
                }
            } else {
                shown.fade = Some(Animated { target: 0.0, ..Animated::at(1.0) });
                cx.emit(PresentationResult::Cancelled);
            }
        }
        self.shown.retain(|shown| !shown.gone);
        for shown in &mut self.shown {
            if let Some(button) = &shown.button {
                let button = button.read(cx);
                shown.stage.follow(button.frame(), button.glass_tint());
            }
            let mut waits = false;
            if let (Stage::Tray(stage), Some((place, since, found))) = (&mut shown.stage, &mut shown.into) {
                match place(window, cx) {
                    Some(frame) => {
                        stage.go_into(frame);
                        *found = true;
                        // The button is whole again, as nothing goes back into it.
                        if let Some(button) = shown.button.take() {
                            button.update(cx, |button, cx| button.lend(false, cx));
                        }
                    }
                    None if *found => {}
                    None if now - *since < LANDS => {
                        stage.wait();
                        waits = true;
                    }
                    None => {
                        stage.close();
                        shown.into = None;
                    }
                }
            }
            let mut moves = match &mut shown.stage {
                Stage::Dialog(stage) => stage.advance(environment, container, window, now, time, cx.reduce_motion()),
                Stage::Menu(stage) => stage.advance(environment, container, window, now, time, cx.reduce_motion()),
                Stage::Popover(stage) => stage.advance(environment, container, time, cx.reduce_motion()),
                Stage::Sheet(stage) => stage.advance(environment, container, screen, time),
                Stage::Tray(stage) => stage.advance(environment, container, time, cx.reduce_motion()),
                Stage::Zoom(stage) => stage.advance(environment, container, screen, time, cx),
            };
            if let Some(fade) = &mut shown.fade {
                moves = follow(fade, Spring::from_response(0.2, 1.0), time, 0.005);
                shown.stage.layer().set_opacity(fade.value.clamp(0.0, 1.0));
            }
            moves |= waits;
            self.moving |= moves;
            if let (Stage::Tray(stage), Some(button)) = (&shown.stage, &shown.button) {
                button.update(cx, |button, cx| button.carry(stage.almost_home(), cx));
            }
            if shown.closing && shown.focus.contains_focused(window, cx) {
                match &shown.previous {
                    Some(previous) => window.focus(previous, cx),
                    None => window.blur(cx),
                }
            }
            if moves || !shown.closing {
                continue;
            }
            shown.gone = true;
            self.moving = true;
            if let Some(button) = &shown.button {
                button.update(cx, |button, cx| button.lend(false, cx));
            }
        }
        if self.moving {
            window.request_animation_frame();
        }
        environment
    }

    /// Elements that draw nothing. They tell assistive tools what is there, which click in the middle
    /// of an element.
    fn described(shown: &Shown, environment: &Environment) -> AnyElement {
        let tint = environment.tint.hsla(environment.appearance);
        match (&shown.stage, &shown.presentation) {
            (Stage::Menu(stage), Presentation::Menu(menu)) => div()
                .id("menu")
                .role(Role::Menu)
                .when_some(menu.title.clone(), |menu, title| menu.aria_label(title))
                .children(stage.items().map(|(item, highlighted, frame)| {
                    over(frame)
                        .id(item.id.clone())
                        .role(Role::MenuItem)
                        .aria_label(item.title.clone())
                        .aria_disabled(!item.enabled)
                        .aria_selected(highlighted || item.checked)
                }))
                .into_any_element(),
            (Stage::Dialog(stage), Presentation::Dialog(dialog)) => {
                let dialog_frame = stage.frame();
                let corner = dialog_frame.origin;
                over(dialog_frame)
                    .id("dialog")
                    .role(Role::AlertDialog)
                    .aria_label(dialog.title.clone())
                    .aria_description(dialog.message.clone())
                    .children(stage.actions().map(|(action, frame)| {
                        let index = dialog.actions.iter().position(|other| other.id == action.id);
                        over(frame.offset(point(-corner.x, -corner.y)))
                            .id(action.id.clone())
                            .role(Role::Button)
                            .aria_label(action.label.clone())
                            .aria_disabled(!action.enabled)
                            .rounded_full()
                            .when_some(index.map(|index| &shown.actions[index]), |button, focus| {
                                button.track_focus(focus)
                            })
                            .focus_visible(move |style| style.border_2().border_color(tint))
                    }))
                    .into_any_element()
            }
            _ => div().into_any_element(),
        }
    }
}

#[derive(Clone, Copy)]
enum Pointer {
    Down(Point),
    Move(Point, bool),
    Up(Point),
}

/// Hears of the mouse before anything else does.
fn listen(host: &Entity<PresentationHost>, window: &mut Window) {
    let handle = host.clone();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if phase.capture() {
            let at = to_point(event.position);
            let taken = handle.update(cx, |host, cx| match event.button {
                _ if host.is_about_before(event.click_count) => true,
                MouseButton::Left => host.pointer(Pointer::Down(at), cx),
                _ => {
                    if matches!(host.current(), Some(Presentation::Menu(_))) {
                        host.dismiss(cx);
                    }
                    !host.is_in_body(at)
                }
            });
            if taken {
                window.prevent_default();
                cx.stop_propagation();
            }
        }
    });
    let handle = host.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase.capture() {
            handle.update(cx, |host, cx| host.pointer(Pointer::Move(to_point(event.position), event.dragging()), cx));
        }
    });
    let handle = host.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase.capture() && event.button == MouseButton::Left {
            handle.update(cx, |host, cx| host.pointer(Pointer::Up(to_point(event.position)), cx));
        }
    });
    let handle = host.clone();
    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
        if phase.capture() {
            if handle.read(cx).is_in_body(to_point(event.position)) {
                return;
            }
            let distance = f64::from(f32::from(event.delta.pixel_delta(window.line_height()).y));
            handle.update(cx, |host, cx| {
                if let Some(Shown { stage: Stage::Menu(stage), .. }) = host.active()
                    && stage.scroll(-distance, to_point(event.position))
                {
                    host.wake(cx);
                }
            });
            cx.stop_propagation();
        }
    });
}

/// Whether the focus is in a text field.
fn takes_text(window: &Window) -> bool {
    window.context_stack().iter().any(|context| context.contains(CONTEXT))
}

impl Render for PresentationHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.subscriptions.is_none() {
            let activation = cx.observe_window_activation(window, |host, window, cx| {
                if !window.is_window_active() && matches!(host.current(), Some(Presentation::Menu(_))) {
                    host.dismiss(cx);
                }
            });
            // Something in the view that had the focus is not there any more. It can have been in front of
            // all of this as well, and then the focus stays there.
            let lost = cx.on_focus_lost(window, |host, window, cx| {
                let Some(shown) = host.active() else { return };
                let is_own = window.focus_lost_restore_target(cx).is_none_or(|around| {
                    shown.focus.contains(&around, window) || around.contains(&shown.focus, window)
                });
                if is_own {
                    window.focus(shown.first_focus(), cx);
                }
            });
            self.subscriptions = Some([activation, lost]);
        }
        if self.shown.is_empty() {
            self.moving = false;
            return div();
        }
        let environment = self.advance(window, cx);
        let host = cx.entity();
        let front = self.front();
        div().absolute().inset_0().children(self.shown.iter().enumerate().map(|(index, shown)| {
            let layer = shown.stage.layer().clone();
            let active = front == Some(index);
            let body = shown.stage.body().map(|(body, _)| {
                let steady = match &shown.stage {
                    Stage::Sheet(stage) => stage.is_steady(),
                    Stage::Tray(stage) => stage.is_steady(),
                    Stage::Zoom(stage) => stage.is_steady(),
                    Stage::Dialog(stage) => stage.is_steady(),
                    _ => true,
                };
                let label = match &shown.presentation {
                    Presentation::Popover(popover) => popover.label.clone(),
                    Presentation::Sheet(sheet) => sheet.label.clone(),
                    Presentation::Tray(tray) => tray.label.clone(),
                    Presentation::Dialog(dialog) => dialog.title.clone(),
                    Presentation::Menu(_) => SharedString::default(),
                };
                body.element(label, active && steady)
            });
            let host = host.clone();
            // It hears of a press after everything in the view did, since it is painted before it.
            let behind = (active && body.is_some()).then(|| {
                let below = host.clone();
                canvas(
                    |_, _, _| {},
                    move |_, (), window, _| {
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                            if phase.bubble() && event.button == MouseButton::Left {
                                below.update(cx, |host, cx| host.press_body(to_point(event.position), cx));
                            }
                        });
                    },
                )
                .absolute()
            });
            // What goes back into a button is on the page already, which may scroll. Where the button is in
            // this frame is known once the page is painted.
            let home = shown.button.clone().filter(|_| shown.closing).map(|button| {
                let frame = button.read(cx).frame();
                (button, frame)
            });
            let picture = canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| {
                    let whole = Bounds::new(Default::default(), window.viewport_size());
                    let mut origin = bounds.origin;
                    if let Some((button, before)) = &home {
                        let now = button.read(cx).frame();
                        if now.size == before.size {
                            let by = now.origin - before.origin;
                            origin += gpui::point(px(by.x as f32), px(by.y as f32));
                        }
                    }
                    paint(&layer, origin, whole, window);
                    if active {
                        listen(&host, window);
                    }
                },
            );
            div()
                .id(("presentation", shown.number))
                .absolute()
                .inset_0()
                .track_focus(&shown.focus)
                .when(active, |view| {
                    view.occlude().capture_key_down(cx.listener(Self::key_before)).on_key_down(cx.listener(Self::key))
                })
                .children(behind)
                .children(body)
                .child(picture.absolute().inset_0())
                .when(active, |view| view.child(Self::described(shown, &environment)))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MenuItem, TextField, init};
    use gpui::{Focusable as _, TestAppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::time::Duration;

    struct Stand {
        host: Entity<PresentationHost>,
        button: Option<Entity<GlassButton>>,
    }

    impl Render for Stand {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let button = self.button.clone().map(|button| div().absolute().top(px(40.0)).left(px(500.0)).child(button));
            div().size_full().children(button).child(self.host.clone())
        }
    }

    fn wait(cx: &mut VisualTestContext, frames: usize) {
        for _ in 0..frames {
            cx.executor().advance_clock(Duration::from_secs_f64(1.0 / 240.0));
            cx.run_until_parked_with_frame();
        }
    }

    /// A menu that is open.
    fn menu(cx: &mut TestAppContext) -> (Entity<Stand>, Entity<PresentationHost>, VisualTestContext) {
        let window = cx.add_window(|_, cx| Stand {
            host: cx.new(PresentationHost::new),
            button: Some(cx.new(|cx| GlassButton::title("Dark", cx).opens_menu())),
        });
        let stand = window.root(cx).unwrap();
        let (host, button) = stand.read_with(cx, |stand, _| (stand.host.clone(), stand.button.clone().unwrap()));
        let mut view = VisualTestContext::from_window(window.into(), cx);
        wait(&mut view, 10);
        let menu = Menu::new()
            .section(["Dark", "Light", "System", "Another", "One more"].map(|name| MenuItem::new(name, name)));
        host.update_in(&mut view, |host, window, cx| host.present_menu(menu, button, window, cx));
        wait(&mut view, 400);
        (stand, host, view)
    }

    /// Counts how often it began anew.
    struct Counted(Rc<std::cell::Cell<usize>>);

    impl Render for Counted {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let begun = self.0.clone();
            window.use_keyed_state("own", cx, move |_, _| begun.set(begun.get() + 1));
            div().size_full()
        }
    }

    #[gpui::test]
    fn a_sheet_goes_on_when_the_menu_below_it_is_gone(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let (_, host, mut view) = menu(cx);
        let begun = Rc::new(std::cell::Cell::new(0));
        let page = view.new(|_| Counted(begun.clone()));
        host.update_in(&mut view, |host, window, cx| {
            host.dismiss(cx);
            host.present_sheet(Sheet::new(page, "Friends").size(gpui::size(px(300.0), px(200.0))), window, cx);
        });
        wait(&mut view, 2);
        assert_eq!(host.read_with(&view, |host, _| host.shown.len()), 2, "the menu is still on its way out");
        wait(&mut view, 400);
        assert_eq!(host.read_with(&view, |host, _| host.shown.len()), 1);
        assert_eq!(begun.get(), 1);
    }

    #[gpui::test]
    fn a_menu_is_gone_when_it_looks_gone(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let (_, host, mut view) = menu(cx);
        host.update(&mut view, |host, cx| host.dismiss(cx));
        let mut frames = 0;
        while host.read_with(&view, |host, _| !host.shown.is_empty()) {
            wait(&mut view, 1);
            frames += 1;
        }
        assert!(frames < 180, "it was there for {frames} frames");
    }

    #[gpui::test]
    fn a_dialog_with_a_field_is_used_from_the_keyboard(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let window = cx.add_window(|_, cx| Stand { host: cx.new(PresentationHost::new), button: None });
        let host = window.root(cx).unwrap().read_with(cx, |stand, _| stand.host.clone());
        let mut view = VisualTestContext::from_window(window.into(), cx);
        let chosen = Rc::new(RefCell::new(Vec::new()));
        let heard = chosen.clone();
        view.update(|_, cx| {
            cx.subscribe(&host, move |_, result, _| {
                if let PresentationResult::Action(id) = result {
                    heard.borrow_mut().push(id.clone());
                }
            })
            .detach();
        });
        let field = view.update(|_, cx| cx.new(|cx| TextField::new("Name", cx)));
        let written = field.clone();
        let dialog = move |can_go_on: bool, cx: &gpui::App| {
            let main = DialogAction::new("main", "Create").preferred().keeps_open();
            Dialog {
                title: "New".into(),
                actions: vec![
                    DialogAction::new("cancel", "Cancel").cancels(),
                    if can_go_on { main } else { main.disabled() },
                    DialogAction::new("other", "Something Else"),
                ],
                content: Some(DialogContent::new(written.clone(), px(36.0)).focus(written.focus_handle(cx))),
                ..Dialog::default()
            }
        };
        host.update_in(&mut view, |host, window, cx| host.present_dialog(dialog(false, cx), window, cx));
        wait(&mut view, 200);
        view.simulate_input("ab");
        assert_eq!(field.read_with(&view, |field, _| field.text().to_string()), "ab");
        // Nothing can be done yet.
        view.simulate_keystrokes("enter");
        assert!(chosen.borrow().is_empty());

        host.update_in(&mut view, |host, window, cx| host.turn_dialog(dialog(true, cx), window, cx));
        wait(&mut view, 200);
        view.simulate_keystrokes("enter");
        assert_eq!(*chosen.borrow(), [SharedString::from("main")]);
        view.simulate_input("c");
        assert_eq!(field.read_with(&view, |field, _| field.text().to_string()), "abc", "it keeps the focus");

        // From the field down to the last action, which is the one that cancels.
        view.simulate_keystrokes("tab tab space");
        assert_eq!(chosen.borrow().last(), Some(&SharedString::from("other")));
    }

    #[gpui::test]
    fn a_menu_goes_with_its_button(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let (stand, host, mut view) = menu(cx);
        host.update(&mut view, |host, cx| host.dismiss(cx));
        wait(&mut view, 20);
        let button = stand.update(&mut view, |stand, cx| {
            cx.notify();
            stand.button.take().unwrap()
        });
        wait(&mut view, 3);
        assert!(host.read_with(&view, |host, _| host.shown.is_empty()), "it is still there without its button");
        assert!(!button.read_with(&view, |button, _| button.is_lent()), "the button would come back without its glass");
    }

    #[gpui::test]
    fn an_open_menu_fades_when_its_button_leaves(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let (stand, host, mut view) = menu(cx);
        stand.update(&mut view, |stand, cx| {
            stand.button = None;
            cx.notify();
        });
        wait(&mut view, 10);
        let opacity = host.read_with(&view, |host, _| host.shown[0].stage.layer().opacity());
        assert!((0.1..0.99).contains(&opacity), "{opacity}");
        wait(&mut view, 100);
        assert!(host.read_with(&view, |host, _| host.shown.is_empty()));
    }

    #[gpui::test]
    fn the_second_click_on_a_button_chooses_nothing_on_its_menu(cx: &mut TestAppContext) {
        let (_, host, mut view) = menu(cx);
        let at = host.read_with(&view, |host, _| match &host.shown[0].stage {
            Stage::Menu(stage) => stage.items().next().unwrap().2.center(),
            _ => unreachable!(),
        });
        let position = gpui::point(px(at.x as f32), px(at.y as f32));
        let mut click = |click_count| {
            let button = MouseButton::Left;
            view.simulate_event(MouseDownEvent { button, position, click_count, ..Default::default() });
            view.simulate_event(MouseUpEvent { button, position, click_count, ..Default::default() });
            host.read_with(&view, |host, _| host.shown.iter().filter(|shown| !shown.closing).count())
        };
        assert_eq!([click(2), click(3)], [1, 1], "it stays open");
        assert_eq!(click(1), 0, "it is chosen");
    }

    #[gpui::test]
    fn a_menu_that_is_let_go_gives_its_button_back_at_once(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let (stand, host, mut view) = menu(cx);
        let button = stand.read_with(&view, |stand, _| stand.button.clone().unwrap());
        assert!(button.read_with(&view, |button, _| button.is_lent()));
        host.update(&mut view, |host, cx| host.let_go(cx));
        assert!(!button.read_with(&view, |button, _| button.is_lent()));
        wait(&mut view, 8);
        let opacity = host.read_with(&view, |host, _| host.shown[0].stage.layer().opacity());
        assert!((0.1..0.99).contains(&opacity), "{opacity}");
        wait(&mut view, 100);
        assert!(host.read_with(&view, |host, _| host.shown.is_empty()));
    }

    #[gpui::test]
    fn a_dialog_can_be_as_wide_as_what_it_tells(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let window = cx.add_window(|_, cx| Stand { host: cx.new(PresentationHost::new), button: None });
        let host = window.root(cx).unwrap().read_with(cx, |stand, _| stand.host.clone());
        let mut view = VisualTestContext::from_window(window.into(), cx);
        let dialog = |width| Dialog {
            title: "New".into(),
            actions: vec![DialogAction::new("done", "Done").preferred()],
            width,
            ..Dialog::default()
        };
        let mut frame = |width| {
            host.update_in(&mut view, |host, window, cx| host.present_dialog(dialog(width), window, cx));
            wait(&mut view, 200);
            host.read_with(&view, |host, _| match &host.shown.last().unwrap().stage {
                Stage::Dialog(stage) => stage.frame(),
                _ => unreachable!(),
            })
        };
        let [usual, wide] = [None, Some(px(440.0))].map(&mut frame);
        assert_eq!(wide.size.width, 440.0);
        assert!(wide.size.height > usual.size.height, "its title is larger");
        assert_eq!(wide.center().x, usual.center().x);
    }

    struct High(f32);

    impl Render for High {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w_full().h(px(self.0))
        }
    }

    fn tray_of(host: &Entity<PresentationHost>, view: &VisualTestContext) -> Rect {
        host.read_with(view, |host, _| match &host.shown[0].stage {
            Stage::Tray(stage) => stage.frame(),
            _ => panic!("it is no tray"),
        })
    }

    #[gpui::test]
    fn a_tray_is_as_high_as_what_is_on_it_and_goes_back_into_its_button(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let window = cx.add_window(|_, cx| Stand {
            host: cx.new(PresentationHost::new),
            button: Some(cx.new(|cx| GlassButton::title("Set Up", cx))),
        });
        let stand = window.root(cx).unwrap();
        let (host, button) = stand.read_with(cx, |stand, _| (stand.host.clone(), stand.button.clone().unwrap()));
        let mut view = VisualTestContext::from_window(window.into(), cx);
        wait(&mut view, 10);
        let high = view.update(|_, cx| cx.new(|_| High(200.0)));
        let tray = Tray::new(high.clone(), "Two-step sign-in", px(400.0));
        host.update_in(&mut view, |host, window, cx| host.present_tray(tray, Some(button.clone()), window, cx));
        wait(&mut view, 3);
        assert!(button.read_with(&view, |button, _| button.is_lent()));
        wait(&mut view, 240);
        let first = tray_of(&host, &view);
        assert_eq!([first.size.width, first.size.height], [400.0, 200.0]);

        high.update(&mut view, |high, cx| {
            high.0 = 320.0;
            cx.notify();
        });
        wait(&mut view, 20);
        let between = tray_of(&host, &view).size.height;
        assert!((205.0..319.0).contains(&between), "it jumped to {between}");
        wait(&mut view, 240);
        let last = tray_of(&host, &view);
        assert_eq!(last.size.height, 320.0);
        assert!((last.center().y - first.center().y).abs() < 1.0, "it stays in the middle");

        host.update(&mut view, |host, cx| host.dismiss(cx));
        let mut frames = 0;
        while host.read_with(&view, |host, _| !host.shown.is_empty()) {
            wait(&mut view, 1);
            frames += 1;
        }
        assert!((40..200).contains(&frames), "it took {frames} frames");
        assert!(!button.read_with(&view, |button, _| button.is_lent()), "the button is without its glass");
    }

    #[gpui::test]
    fn a_sheet_becomes_another_where_it_is(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let window = cx.add_window(|_, cx| Stand { host: cx.new(PresentationHost::new), button: None });
        let host = window.root(cx).unwrap().read_with(cx, |stand, _| stand.host.clone());
        let mut view = VisualTestContext::from_window(window.into(), cx);
        let sheet = |width: f32, height: f32, view: &mut VisualTestContext| {
            Sheet::new(view.update(|_, cx| cx.new(|_| High(100.0))), "Watch Party")
                .size(gpui::size(px(width), px(height)))
        };
        let frame = |view: &VisualTestContext| {
            host.read_with(view, |host, _| match &host.shown[..] {
                [Shown { stage: Stage::Sheet(stage), closing: false, .. }] => stage.frame(),
                _ => panic!("there is not one sheet"),
            })
        };
        let small = sheet(420.0, 200.0, &mut view);
        host.update_in(&mut view, |host, window, cx| host.present_sheet(small, window, cx));
        wait(&mut view, 240);
        let first = frame(&view);
        let large = sheet(600.0, 400.0, &mut view);
        host.update_in(&mut view, |host, window, cx| host.turn_sheet(large, window, cx));
        wait(&mut view, 2);
        assert!(frame(&view).size.width < first.size.width + 60.0, "it jumped");
        wait(&mut view, 240);
        let last = frame(&view);
        assert!(last.size.width - first.size.width > 170.0 && last.size.height - first.size.height > 170.0);
        assert!((last.center().x - first.center().x).abs() < 1.0);
        assert!(host.read_with(&view, |host, _| !host.is_animating()));
    }

    #[gpui::test]
    fn a_sheet_turns_around_when_it_is_asked_for_again(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let window = cx.add_window(|_, cx| Stand { host: cx.new(PresentationHost::new), button: None });
        let host = window.root(cx).unwrap().read_with(cx, |stand, _| stand.host.clone());
        let mut view = VisualTestContext::from_window(window.into(), cx);
        let place = gpui::bounds(gpui::point(px(10.0), px(10.0)), gpui::size(px(80.0), px(45.0)));
        for grows in [true, false] {
            let lent = Rc::new(std::cell::Cell::new(false));
            let present = |view: &mut VisualTestContext| {
                let mut sheet = Sheet::new(view.update(|_, cx| cx.new(|_| High(100.0))), "Title");
                let lend = lent.clone();
                let zoom = || Zoom::new(Layer::new(), 8.0, move |_| Some(place), move |is_lent, _| lend.set(is_lent));
                sheet.zoom = grows.then(zoom);
                host.update_in(view, |host, window, cx| host.present_sheet(sheet, window, cx));
            };
            let drawn = |view: &VisualTestContext| {
                host.read_with(view, |host, _| match &host.shown[..] {
                    [Shown { stage: Stage::Zoom(stage), .. }] => stage.drawn(),
                    [Shown { stage: Stage::Sheet(stage), .. }] => stage.frame(),
                    _ => panic!("there is not one sheet"),
                })
            };
            present(&mut view);
            wait(&mut view, 400);
            let whole = drawn(&view);
            host.update(&mut view, |host, cx| host.dismiss(cx));
            wait(&mut view, 24);
            let before = drawn(&view);
            present(&mut view);
            wait(&mut view, 2);
            let after = drawn(&view);
            let by = after.origin - before.origin;
            assert!(before != whole && by.x.abs().max(by.y.abs()) < 60.0, "it went from {before:?} to {after:?}");
            wait(&mut view, 400);
            assert_eq!(drawn(&view), whole);
            assert_eq!(lent.get(), grows, "the sheet still stands for it");
            host.update(&mut view, |host, cx| host.dismiss(cx));
            wait(&mut view, 400);
        }
    }

    #[gpui::test]
    fn a_sheet_goes_where_it_is_when_its_page_leaves(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let window = cx.add_window(|_, cx| Stand { host: cx.new(PresentationHost::new), button: None });
        let host = window.root(cx).unwrap().read_with(cx, |stand, _| stand.host.clone());
        let mut view = VisualTestContext::from_window(window.into(), cx);
        // Right after it was sent back, and on its way.
        for frames in [0, 20] {
            let lent = Rc::new(std::cell::Cell::new(false));
            let lend = lent.clone();
            let place = gpui::bounds(gpui::point(px(10.0), px(10.0)), gpui::size(px(80.0), px(45.0)));
            let zoom = Zoom::new(Layer::new(), 8.0, move |_| Some(place), move |is_lent, _| lend.set(is_lent));
            let mut sheet = Sheet::new(view.update(|_, cx| cx.new(|_| High(100.0))), "Title");
            sheet.zoom = Some(zoom);
            host.update_in(&mut view, |host, window, cx| host.present_sheet(sheet, window, cx));
            wait(&mut view, 400);
            assert!(lent.get());
            let drawn = |view: &VisualTestContext| {
                host.read_with(view, |host, _| match &host.shown[..] {
                    [Shown { stage: Stage::Zoom(stage), .. }] => stage.drawn(),
                    _ => panic!("there is not one sheet"),
                })
            };
            host.update(&mut view, |host, cx| host.dismiss(cx));
            wait(&mut view, frames);
            let before = drawn(&view);
            host.update(&mut view, |host, cx| host.let_go_of_sheets(cx));
            assert!(!lent.get(), "the page has it back at once");
            wait(&mut view, 25);
            let after = drawn(&view);
            let by = after.origin - before.origin;
            let wider = after.size.width - before.size.width;
            assert!(by.x.abs().max(by.y.abs()).max(wider.abs()) < 0.5, "it went from {before:?} to {after:?}");
            wait(&mut view, 400);
            assert!(host.read_with(&view, |host, _| host.shown.is_empty()));
            assert!(!lent.get());
        }
    }

    /// A page with a sheet, and a view in front of both whose button can go.
    struct Front {
        host: Entity<PresentationHost>,
        own: FocusHandle,
        button: FocusHandle,
        has_button: bool,
    }

    impl Render for Front {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let button = self.has_button.then(|| div().track_focus(&self.button).size(px(20.0)));
            div()
                .size_full()
                .child(self.host.clone())
                .child(div().absolute().size_full().track_focus(&self.own).children(button))
        }
    }

    #[gpui::test]
    fn a_sheet_does_not_take_the_focus_of_what_is_in_front_of_it(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let window = cx.add_window(|window, cx| {
            // The app gives it to what is around, before the sheet hears of it.
            cx.on_focus_lost(window, |_, window, cx| {
                if let Some(around) = window.focus_lost_restore_target(cx) {
                    window.focus(&around, cx);
                }
            })
            .detach();
            Front {
                host: cx.new(PresentationHost::new),
                own: cx.focus_handle(),
                button: cx.focus_handle(),
                has_button: true,
            }
        });
        let front = window.root(cx).unwrap();
        let mut view = VisualTestContext::from_window(window.into(), cx);
        let host = front.read_with(&view, |front, _| front.host.clone());
        let sheet = Sheet::new(view.update(|_, cx| cx.new(|_| High(100.0))), "A Title");
        host.update_in(&mut view, |host, window, cx| host.present_sheet(sheet, window, cx));
        wait(&mut view, 60);
        front.update_in(&mut view, |front, window, cx| window.focus(&front.button, cx));
        wait(&mut view, 2);
        front.update(&mut view, |front, cx| {
            front.has_button = false;
            cx.notify();
        });
        wait(&mut view, 3);
        assert!(front.update_in(&mut view, |front, window, _| front.own.is_focused(window)), "the sheet has the keys");
    }

    #[gpui::test]
    fn a_tray_does_without_a_button_that_left(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let window = cx.add_window(|_, cx| Stand {
            host: cx.new(PresentationHost::new),
            button: Some(cx.new(|cx| GlassButton::title("Remove", cx))),
        });
        let stand = window.root(cx).unwrap();
        let (host, button) = stand.read_with(cx, |stand, _| (stand.host.clone(), stand.button.clone().unwrap()));
        let mut view = VisualTestContext::from_window(window.into(), cx);
        wait(&mut view, 10);
        let tray = Tray::new(view.update(|_, cx| cx.new(|_| High(200.0))), "Remove", px(400.0));
        host.update_in(&mut view, |host, window, cx| host.present_tray(tray, Some(button.clone()), window, cx));
        wait(&mut view, 240);
        stand.update(&mut view, |stand, cx| {
            stand.button = None;
            cx.notify();
        });
        wait(&mut view, 10);
        assert!(host.read_with(&view, |host, _| !host.shown[0].closing), "it stays");
        host.update(&mut view, |host, cx| host.dismiss(cx));
        wait(&mut view, 240);
        assert!(host.read_with(&view, |host, _| host.shown.is_empty()));
    }

    struct Page {
        host: Entity<PresentationHost>,
        heard: Rc<RefCell<Vec<String>>>,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let heard = self.heard.clone();
            div()
                .size_full()
                .on_key_down(move |event, _, _| heard.borrow_mut().push(event.keystroke.key.clone()))
                .child(self.host.clone())
        }
    }

    #[gpui::test]
    fn a_field_on_a_sheet_can_be_typed_into(cx: &mut TestAppContext) {
        cx.update(init).unwrap();
        let heard = Rc::<RefCell<Vec<String>>>::default();
        let window = cx.add_window(|_, cx| Page { host: cx.new(PresentationHost::new), heard: heard.clone() });
        let host = window.root(cx).unwrap().read_with(cx, |page, _| page.host.clone());
        let mut view = VisualTestContext::from_window(window.into(), cx);
        let field = view.new(|cx| TextField::new("Name", cx));
        host.update_in(&mut view, |host, window, cx| {
            host.present_sheet(Sheet::new(field.clone(), "Sheet"), window, cx)
        });
        view.run_until_parked();
        view.simulate_keystrokes("x");
        assert_eq!(*heard.borrow(), [""; 0], "the page is behind the sheet");
        let focus = field.read_with(&view, |field, cx| field.focus_handle(cx));
        view.update(|window, cx| window.focus(&focus, cx));
        view.run_until_parked();
        view.simulate_input("one/two");
        field.read_with(&view, |field, _| assert_eq!(field.text(), "one/two"));
    }
}
