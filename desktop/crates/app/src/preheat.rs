//! Loads what a card opens before it is pressed, and draws the overlay that shows how that goes.
//!
//! `polarity_preheat` says what to load. This gives it the moves of the pointer, the cards of the last frame and the
//! state of the app, and passes its answers to the store. The overlay (`Ctrl+Alt+P` / `Cmd+Alt+P`) costs nothing while
//! it is off: no move of the pointer asks for a frame.

use crate::design::{HEADER_LOGO, header, paragraph, text_at};
use crate::store::{PreheatSlotStatus, Store};
use gpui::{
    App, BorderStyle, Bounds, Context, Entity, FocusHandle, Font, FontWeight, Global, Hsla, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, PathBuilder, Pixels, Point, ScrollEvent, SharedString, Size, Task,
    WeakEntity, Window, canvas, div, fill, hsla, point, prelude::*, px, quad, size,
};
use polarity_backend::title::Title;
use polarity_preheat::{
    Action, CardStatus, Conditions, FOCUS_REST, Forecast, ForecastCard, Hold, Landing, Rect, Target, TargetId, Tier,
    Vec2,
};
use std::collections::{HashMap, VecDeque};
use std::f64::consts::TAU;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::color::Color;
use uiui::text::TextStyle;

/// Cards of one frame that are looked at.
const MOST_CARDS: usize = 128;
/// A card that was loaded and not opened for this long was loaded for nothing.
const UNOPENED: Duration = Duration::from_secs(5);
/// A load cancelled sooner than this cost almost nothing.
const WASTED_AFTER: Duration = Duration::from_millis(150);
const TIDY_PACE: Duration = Duration::from_millis(250);
const POWER_PACE: Duration = Duration::from_secs(10);
/// Frames further apart than this were not meant to follow each other.
const FRAME_REST: Duration = Duration::from_millis(150);
/// One late frame says nothing. This many in a row do.
const LATE_FRAMES: u32 = 3;
/// How long a green `+XXX ms` hit flash lingers in the overlay after clicking a preheated card.
const HIT_FLASH_DURATION: Duration = Duration::from_millis(1200);
const ELLIPSE_SEGMENTS: usize = 32;

/// Deterministic 64-bit FNV-1a target identifier for a `Title::id` (never returns `0`).
pub fn title_target_id(title_id: &str) -> TargetId {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in title_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    if hash == 0 { 1 } else { hash }
}

/// Which foreground layer is currently allowed to contribute clickable cards to Preheat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActiveLayer {
    /// Main catalog / browse / search / library page is unobstructed.
    #[default]
    Page,
    /// A `Detail` or `Portrait` sheet in `PresentationHost` is foreground; background page cards are occluded.
    Sheet,
    /// Player, settings, login, profile picker, bin, categories, menu, dialog, or resize is active.
    Suppressed,
}

/// Foreground host snapshot updated from `Shell::render` each frame.
#[derive(Clone, Copy, Debug)]
pub struct FrameContext {
    pub active_layer: ActiveLayer,
    pub is_resizing: bool,
    pub is_focused: bool,
    pub viewport: Size<Pixels>,
}

impl Default for FrameContext {
    fn default() -> Self {
        Self {
            active_layer: ActiveLayer::Page,
            is_resizing: false,
            is_focused: true,
            viewport: size(px(1280.0), px(820.0)),
        }
    }
}

/// A card of the last frame.
#[derive(Clone)]
struct PaintedCard {
    id: TargetId,
    title: Rc<Title>,
    art: Vec<String>,
    logo: Option<String>,
    bounds: Rect,
}

#[derive(Clone, Copy, Debug)]
struct Load {
    began: Instant,
    has_ended: bool,
}

#[derive(Clone, Copy, Debug)]
struct HitFlash {
    bounds: Rect,
    lead_ms: u32,
    at: Instant,
}

pub struct Preheat {
    engine: polarity_preheat::Preheat,
    epoch: Instant,
    accepting_cards: bool,
    frame_ctx: FrameContext,
    cards: Vec<PaintedCard>,
    last_frame_at: Option<Instant>,
    late_frames: u32,
    tidied_at: Option<Instant>,
    power_read_at: Option<Instant>,
    saves_power: bool,
    loads: HashMap<TargetId, Load>,
    /// It may lie outside the window until the page has scrolled to it, so it is not always among `cards`.
    focused: Option<PaintedCard>,
    focus_rest: Option<Task<()>>,
    hit_flashes: [Option<HitFlash>; 4],
    hit_flash_head: usize,
    overlay_enabled: bool,
    overlay_dirty: bool,
    repaint_scheduled: bool,
    overlay_view: Option<WeakEntity<PreheatOverlay>>,
}

impl Default for Preheat {
    fn default() -> Self {
        Self {
            engine: polarity_preheat::Preheat::new(),
            epoch: Instant::now(),
            accepting_cards: false,
            frame_ctx: FrameContext::default(),
            cards: Vec::new(),
            last_frame_at: None,
            late_frames: 0,
            tidied_at: None,
            power_read_at: None,
            saves_power: false,
            loads: HashMap::new(),
            focused: None,
            focus_rest: None,
            hit_flashes: [None; 4],
            hit_flash_head: 0,
            overlay_enabled: false,
            overlay_dirty: false,
            repaint_scheduled: false,
            overlay_view: None,
        }
    }
}

impl Global for Preheat {}

impl Preheat {
    fn now_s(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.epoch).as_secs_f64()
    }

    fn begin_paint_frame(&mut self, now: Instant, refresh_interval: Option<Duration>) {
        let on_time = refresh_interval.unwrap_or(Duration::from_micros(16_667));
        let gap = self.last_frame_at.map(|last| now.saturating_duration_since(last));
        let is_late = gap.is_some_and(|gap| gap < FRAME_REST && gap > on_time.mul_f64(1.5));
        self.late_frames = if is_late { self.late_frames + 1 } else { 0 };
        self.last_frame_at = Some(now);
        self.cards.clear();
        self.accepting_cards = self.frame_ctx.active_layer == ActiveLayer::Page && !self.frame_ctx.is_resizing;
    }

    fn has_slow_frames(&self, now: Instant) -> bool {
        self.late_frames >= LATE_FRAMES
            && self.last_frame_at.is_some_and(|last| now.saturating_duration_since(last) < FRAME_REST)
    }

    fn enter_sheet_layer(&mut self) {
        if self.frame_ctx.active_layer == ActiveLayer::Sheet && !self.frame_ctx.is_resizing {
            self.accepting_cards = true;
        }
    }

    fn register_card(
        &mut self,
        bounds: Bounds<Pixels>,
        mask: Bounds<Pixels>,
        title: &Rc<Title>,
        art: &[String],
        logo: Option<&str>,
    ) {
        if !self.accepting_cards || self.cards.len() >= MOST_CARDS || bounds.is_empty() {
            return;
        }
        let viewport = Bounds::new(Point::default(), self.frame_ctx.viewport);
        let clip = viewport.intersect(&mask);
        if clip.is_empty() {
            return;
        }
        let visible = bounds.intersect(&clip);
        if visible.is_empty() || !clip.contains(&bounds.center()) {
            return;
        }
        let id = title_target_id(&title.id);
        if self.cards.iter().any(|card| card.id == id) {
            // Same title already painted in this frame; keep the first foreground occurrence.
            return;
        }
        let rect = Rect::new(
            f64::from(f32::from(bounds.origin.x)),
            f64::from(f32::from(bounds.origin.y)),
            f64::from(f32::from(bounds.size.width)),
            f64::from(f32::from(bounds.size.height)),
        );
        self.cards.push(PaintedCard {
            id,
            title: title.clone(),
            art: art.to_vec(),
            logo: logo.map(str::to_owned),
            bounds: rect,
        });
    }

    fn record_hit_flash(&mut self, bounds: Rect, lead_ms: u32, now: Instant) {
        self.hit_flashes[self.hit_flash_head] = Some(HitFlash { bounds, lead_ms, at: now });
        self.hit_flash_head = (self.hit_flash_head + 1) % self.hit_flashes.len();
    }
}

/// Update foreground/occlusion context from `Shell::render`.
pub fn update_frame_context(ctx: FrameContext, cx: &mut App) {
    let preheat = cx.default_global::<Preheat>();
    preheat.frame_ctx = ctx;
}

/// Toggle the Preheat visual overlay HUD (`Ctrl+Alt+P` / `Cmd+Alt+P`). Returns the new enabled state.
pub fn toggle_overlay(window: &mut Window, cx: &mut App) -> bool {
    let preheat = cx.default_global::<Preheat>();
    preheat.overlay_enabled = !preheat.overlay_enabled;
    preheat.overlay_dirty = preheat.overlay_enabled;
    preheat.repaint_scheduled = false;
    let enabled = preheat.overlay_enabled;
    if enabled {
        schedule_overlay_repaint(window, cx);
    }
    enabled
}

pub fn is_overlay_enabled(cx: &App) -> bool {
    cx.try_global::<Preheat>().is_some_and(|preheat| preheat.overlay_enabled)
}

pub fn set_overlay_view(view: Option<WeakEntity<PreheatOverlay>>, cx: &mut App) {
    cx.default_global::<Preheat>().overlay_view = view;
}

/// Schedule at most one VSync-coalesced repaint on the standalone `PreheatOverlay` leaf view.
/// Guaranteed zero-cost no-op when overlay is OFF.
fn schedule_overlay_repaint(window: &mut Window, cx: &mut App) {
    let should_schedule = {
        let preheat = cx.default_global::<Preheat>();
        if !preheat.overlay_enabled {
            return;
        }
        preheat.overlay_dirty = true;
        if preheat.repaint_scheduled {
            false
        } else {
            preheat.repaint_scheduled = true;
            true
        }
    };
    if !should_schedule {
        return;
    }
    window.on_next_frame(|window, cx| {
        let view = {
            let preheat = cx.default_global::<Preheat>();
            preheat.repaint_scheduled = false;
            let dirty = std::mem::take(&mut preheat.overlay_dirty);
            if !preheat.overlay_enabled || !dirty {
                return;
            }
            preheat.overlay_view.clone()
        };
        if let Some(view) = view {
            let _ = view.update(cx, |_, cx| cx.notify());
        } else {
            window.refresh();
        }
    });
}

fn header_and_logo_pixels(window: &Window) -> ([u32; 2], [u32; 2]) {
    let scale = f64::from(window.scale_factor());
    let h = header(window);
    let header_px = [(h.width * scale).round().max(1.0) as u32, (h.height * scale).round().max(1.0) as u32];
    let logo_px = [(HEADER_LOGO[0] * scale).round().max(1.0) as u32, (HEADER_LOGO[1] * scale).round().max(1.0) as u32];
    (header_px, logo_px)
}

/// Passes what the engine asks for to the store. Returns `false` if the store put a load off.
fn dispatch(actions: Vec<Action>, store: &Entity<Store>, window: &Window, cx: &mut App) -> bool {
    let mut is_taken = true;
    for action in actions {
        match action {
            Action::Start { id, tier } => is_taken &= start(id, tier, store, window, cx),
            Action::Cancel { id } => cancel(id, store, cx),
        }
    }
    is_taken
}

fn start(id: TargetId, tier: Tier, store: &Entity<Store>, window: &Window, cx: &mut App) -> bool {
    let now = cx.background_executor().now();
    let preheat = cx.default_global::<Preheat>();
    let card = preheat.cards.iter().chain(&preheat.focused).find(|card| card.id == id).cloned();
    let Some(PaintedCard { title, art, logo, .. }) = card else {
        preheat.engine.ended(id, false);
        return true;
    };
    if tier == Tier::Local {
        store.update(cx, |store, cx| store.preheat_t0(&title, cx));
        return true;
    }
    let (has_warm, has_full) = store.read(cx).preheat_is_cached(&title, &art);
    let is_here = if tier == Tier::Full { has_full } else { has_warm };
    if is_here {
        cx.default_global::<Preheat>().engine.ended(id, true);
        return true;
    }
    let (header, header_logo) = header_and_logo_pixels(window);
    let is_taken = store.update(cx, |store, cx| match tier {
        Tier::Full => store.preheat_t2(id, &title, &art, logo.as_deref(), header, header_logo, cx),
        _ => store.preheat_t1(id, &title, &art, logo.as_deref(), header, cx),
    });
    let preheat = cx.default_global::<Preheat>();
    if is_taken {
        preheat.loads.entry(id).or_insert(Load { began: now, has_ended: false }).has_ended = false;
    } else {
        let now_s = preheat.now_s(now);
        preheat.engine.declined(id, now_s);
    }
    is_taken
}

fn cancel(id: TargetId, store: &Entity<Store>, cx: &mut App) {
    let now = cx.background_executor().now();
    store.update(cx, |store, _| store.preheat_cancel(id));
    let preheat = cx.default_global::<Preheat>();
    if preheat.loads.remove(&id).is_some_and(|load| now.saturating_duration_since(load.began) >= WASTED_AFTER) {
        preheat.engine.wasted(id);
    }
}

/// Tells the engine which loads came to an end, and lets go of those that nobody opened.
fn sync_loads(store: &Entity<Store>, now: Instant, cx: &mut App) {
    let unopened = store.update(cx, |store, cx| {
        let preheat = cx.default_global::<Preheat>();
        for (id, load) in preheat.loads.iter_mut().filter(|(_, load)| !load.has_ended) {
            let status = store.preheat_status(*id);
            if status != PreheatSlotStatus::Fetching {
                load.has_ended = true;
                preheat.engine.ended(*id, status == PreheatSlotStatus::Ready);
            }
        }
        if preheat.tidied_at.is_some_and(|at| now.saturating_duration_since(at) < TIDY_PACE) {
            return Vec::new();
        }
        preheat.tidied_at = Some(now);
        let is_unopened = |id: &TargetId, load: &Load| {
            now.saturating_duration_since(load.began) >= UNOPENED && !preheat.engine.is_wanted(*id)
        };
        preheat.loads.iter().filter(|(id, load)| is_unopened(id, load)).map(|(id, _)| *id).collect()
    });
    for id in unopened {
        cancel(id, store, cx);
    }
}

fn place(at: Point<Pixels>) -> Vec2 {
    Vec2::new(f64::from(f32::from(at.x)), f64::from(f32::from(at.y)))
}

fn handle_mouse_move(event: &MouseMoveEvent, store: &Entity<Store>, window: &mut Window, cx: &mut App) {
    let now = cx.background_executor().now();
    sync_loads(store, now, cx);
    let actions = store.update(cx, |store, cx| {
        let preheat = cx.default_global::<Preheat>();
        if preheat.power_read_at.is_none_or(|at| now.saturating_duration_since(at) >= POWER_PACE) {
            preheat.power_read_at = Some(now);
            preheat.saves_power = crate::power::is_saving();
        }
        let conditions = Conditions {
            is_resizing: store.is_resizing(),
            is_covered: preheat.frame_ctx.active_layer == ActiveLayer::Suppressed,
            is_focused: preheat.frame_ctx.is_focused,
            is_dragging: event.pressed_button.is_some(),
            has_slow_frames: preheat.has_slow_frames(now),
            is_rate_limited: store.backend.catalog.is_rate_limited(),
            visible_loading: store.visible_loading(),
            decoder_headroom: store.backend.pictures.decoder_headroom(),
            is_memory_full: store.is_preheat_memory_full(),
            saves_power: preheat.saves_power,
        };
        let now_s = preheat.now_s(now);
        let cards = preheat.cards.iter().map(|card| Target { id: card.id, bounds: card.bounds });
        preheat.engine.pointer(place(event.position), now_s, cards, &conditions)
    });
    dispatch(actions, store, window, cx);
    schedule_overlay_repaint(window, cx);
}

fn handle_mouse_down(event: &MouseDownEvent, store: &Entity<Store>, window: &mut Window, cx: &mut App) {
    if event.button != MouseButton::Left || store.read(cx).is_resizing() {
        return;
    }
    let preheat = cx.default_global::<Preheat>();
    let at = place(event.position);
    if preheat.frame_ctx.active_layer == ActiveLayer::Suppressed {
        return;
    }
    let Some(id) = preheat.cards.iter().rev().find(|card| card.bounds.contains(at)).map(|card| card.id) else { return };
    let actions = preheat.engine.pressed(id);
    dispatch(actions, store, window, cx);
    schedule_overlay_repaint(window, cx);
}

fn handle_mouse_exit(store: &Entity<Store>, window: &mut Window, cx: &mut App) {
    sync_loads(store, cx.background_executor().now(), cx);
    let actions = cx.default_global::<Preheat>().engine.left();
    dispatch(actions, store, window, cx);
    schedule_overlay_repaint(window, cx);
}

fn handle_scroll(window: &mut Window, cx: &mut App) {
    let now = cx.background_executor().now();
    let preheat = cx.default_global::<Preheat>();
    let now_s = preheat.now_s(now);
    preheat.engine.scrolled(now_s);
    schedule_overlay_repaint(window, cx);
}

/// Zero-paint root capture canvas mounted first in `Shell::render`.
/// Clears the cards of the last frame at the start of every paint pass and installs `DispatchPhase::Capture`
/// window-level mouse and scroll listeners before any child element can intercept events.
pub fn capture_canvas(store: Entity<Store>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_bounds, (), window, cx| {
            let now = cx.background_executor().now();
            let refresh = window.refresh_interval(cx);
            cx.default_global::<Preheat>().begin_paint_frame(now, refresh);

            let s_move = store.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() {
                    handle_mouse_move(event, &s_move, window, cx);
                }
            });
            let s_down = store.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase.capture() {
                    handle_mouse_down(event, &s_down, window, cx);
                }
            });
            let s_exit = store.clone();
            window.on_mouse_event(move |_: &MouseExitEvent, phase, window, cx| {
                if phase.capture() {
                    handle_mouse_exit(&s_exit, window, cx);
                }
            });
            window.on_mouse_event(move |_: &ScrollEvent, phase, window, cx| {
                if phase.capture() {
                    handle_scroll(window, cx);
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// Zero-paint barrier canvas placed directly before `PresentationHost` in `Shell::render`.
/// Enables card registration strictly for the foreground `Detail` / `Portrait` sheet so
/// background occluded page cards painted earlier in the frame are ignored.
pub fn sheet_barrier_canvas() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_bounds, (), _window, cx| {
            cx.default_global::<Preheat>().enter_sheet_layer();
        },
    )
    .absolute()
    .inset_0()
}

/// Called during `card()` paint for every eligible clickable title card.
pub fn register_painted_card(
    bounds: Bounds<Pixels>,
    mask: Bounds<Pixels>,
    title: &Rc<Title>,
    art: &[String],
    logo: Option<&str>,
    cx: &mut App,
) {
    cx.default_global::<Preheat>().register_card(bounds, mask, title, art, logo);
}

/// The keyboard or a gamepad came to a card. What its page needs is loaded once it stays there.
pub fn on_focus_card(
    title: &Rc<Title>,
    art: &[String],
    logo: Option<&str>,
    focus: &FocusHandle,
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut App,
) {
    let id = title_target_id(&title.id);
    let preheat = cx.default_global::<Preheat>();
    if preheat.frame_ctx.active_layer == ActiveLayer::Suppressed
        || preheat.focused.as_ref().is_some_and(|card| card.id == id)
    {
        return;
    }
    preheat.focused = Some(PaintedCard {
        id,
        title: title.clone(),
        art: art.to_vec(),
        logo: logo.map(str::to_owned),
        bounds: Rect::default(),
    });
    sync_loads(store, cx.background_executor().now(), cx);
    let actions = cx.default_global::<Preheat>().engine.focused(id);
    dispatch(actions, store, window, cx);
    schedule_overlay_repaint(window, cx);

    let (focus, store) = (focus.clone(), store.clone());
    let rest = window.spawn(cx, async move |cx| {
        loop {
            cx.background_executor().timer(FOCUS_REST).await;
            if cx.update(|window, cx| focus_rests(id, &focus, &store, window, cx)).unwrap_or(true) {
                return;
            }
        }
    });
    cx.default_global::<Preheat>().focus_rest = Some(rest);
}

/// Returns `false` if the store put the load off, to be asked again.
fn focus_rests(id: TargetId, focus: &FocusHandle, store: &Entity<Store>, window: &mut Window, cx: &mut App) -> bool {
    let preheat = cx.default_global::<Preheat>();
    if !focus.is_focused(window) || preheat.frame_ctx.active_layer == ActiveLayer::Suppressed {
        preheat.focused = None;
        return true;
    }
    let actions = preheat.engine.focus_rests(id);
    let is_taken = dispatch(actions, store, window, cx);
    schedule_overlay_repaint(window, cx);
    is_taken
}

/// A title is opened, from a card or from elsewhere.
pub fn on_click_title(title: &Rc<Title>, store: &Entity<Store>, window: &mut Window, cx: &mut App) {
    if title.is_file() {
        return;
    }
    let id = title_target_id(&title.id);
    let now = cx.background_executor().now();
    let is_loaded = store.read(cx).preheat_status(id) != PreheatSlotStatus::Idle;
    let is_cached = store.read(cx).preheat_is_cached(title, &title.wide).0;
    let preheat = cx.default_global::<Preheat>();
    let load = preheat.loads.remove(&id);
    if load.is_none() && is_cached {
        // It was here from an earlier visit, so there was nothing to guess.
        return;
    }
    let lead_ms = load
        .filter(|_| is_loaded || is_cached)
        .map(|load| now.saturating_duration_since(load.began).as_millis().try_into().unwrap_or(u32::MAX));
    let bounds = preheat.cards.iter().find(|card| card.id == id).map(|card| card.bounds);
    if let (Some(lead_ms), Some(bounds)) = (lead_ms, bounds) {
        preheat.record_hit_flash(bounds, lead_ms, now);
    }
    preheat.engine.opened(id, lead_ms);
    schedule_overlay_repaint(window, cx);
}

/// Standalone leaf view mounted ONLY while the Preheat Overlay is toggled ON (`Ctrl+Alt+P` / `Cmd+Alt+P`).
pub struct PreheatOverlay {
    store: Entity<Store>,
}

impl PreheatOverlay {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        set_overlay_view(Some(cx.weak_entity()), cx);
        Self { store }
    }
}

fn format_kb(bytes: usize) -> SharedString {
    if bytes < 1024 * 1024 {
        format!("{} KB", bytes / 1024).into()
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0)).into()
    }
}

fn paint_pill(text: &str, origin: Point<Pixels>, bg: Hsla, ink: Color, mask: Bounds<Pixels>, window: &mut Window) {
    let label: SharedString = text.to_owned().into();
    let style = TextStyle::CAPTION.weight(FontWeight::SEMIBOLD);
    let para = paragraph(&label, style, 200.0, 1, window);
    let pad_x = 6.0_f32;
    let pad_y = 2.0_f32;
    let w = para.width().ceil() as f32 + 2.0 * pad_x;
    let h = style.line_height as f32 + 2.0 * pad_y;
    let pill_bounds = Bounds::new(origin, size(px(w), px(h)));
    window.paint_quad(fill(pill_bounds, bg).corner_radii(px(h * 0.5)));
    let layer = text_at(&para, f64::from(pad_x), f64::from(pad_y), ink, window);
    uiui::paint(&layer, origin, mask, window);
}

/// The outline of the landing, at twice its spread.
fn paint_landing(landing: Landing, window: &mut Window) {
    let mut fill_path = PathBuilder::fill();
    let mut stroke_path = PathBuilder::stroke(px(1.5));
    for i in 0..=ELLIPSE_SEGMENTS {
        let (sin, cos) = (TAU * (i as f64 / ELLIPSE_SEGMENTS as f64)).sin_cos();
        let side = Vec2::new(-landing.way.y, landing.way.x);
        let at = landing.center + landing.way.scale(2.0 * landing.along * cos) + side.scale(2.0 * landing.across * sin);
        let pt = point(px(at.x as f32), px(at.y as f32));
        if i == 0 {
            fill_path.move_to(pt);
            stroke_path.move_to(pt);
        } else {
            fill_path.line_to(pt);
            stroke_path.line_to(pt);
        }
    }
    fill_path.close();
    stroke_path.close();
    if let Ok(path) = fill_path.build() {
        window.paint_path(path, hsla(192.0 / 360.0, 0.92, 0.58, 0.14));
    }
    if let Ok(path) = stroke_path.build() {
        window.paint_path(path, hsla(192.0 / 360.0, 0.95, 0.65, 0.55));
    }
}

fn paint_forecast_card(card: ForecastCard, is_top1: bool, mask: Bounds<Pixels>, window: &mut Window) {
    let b = Bounds::new(
        point(px(card.bounds.x as f32), px(card.bounds.y as f32)),
        size(px(card.bounds.w as f32), px(card.bounds.h as f32)),
    );
    if b.is_empty() {
        return;
    }
    let radius = px(16.0);
    let teal = hsla(184.0 / 360.0, 0.80, 0.55, 0.55);
    let purple = hsla(275.0 / 360.0, 0.88, 0.66, 0.95);
    let cyan = hsla(192.0 / 360.0, 0.96, 0.62, 0.92);
    let green = hsla(145.0 / 360.0, 0.78, 0.48, 0.95);
    let amber = hsla(38.0 / 360.0, 0.95, 0.55, 0.95);
    let coral = hsla(6.0 / 360.0, 0.85, 0.60, 0.85);

    // Base candidate border (purple for top-1, subtle teal for secondary).
    if is_top1 {
        window.paint_quad(quad(b, radius, gpui::transparent_black(), px(2.0), purple, BorderStyle::Solid));
    } else if card.share >= 0.02 {
        window.paint_quad(quad(b, radius, gpui::transparent_black(), px(1.5), teal, BorderStyle::Solid));
    }

    // Status-specific outer ring & top-right status pill.
    let status_origin = point(b.right() - px(68.0), b.top() + px(8.0));
    match card.status {
        CardStatus::Loading => {
            window.paint_quad(quad(
                b.dilate(px(2.5)),
                px(18.5),
                gpui::transparent_black(),
                px(2.5),
                cyan,
                BorderStyle::Solid,
            ));
            paint_pill("● fetch", status_origin, amber.opacity(0.92), Color::BLACK, mask, window);
        }
        CardStatus::Ready => {
            window.paint_quad(quad(
                b.dilate(px(2.0)),
                px(18.0),
                gpui::transparent_black(),
                px(2.0),
                green.opacity(0.85),
                BorderStyle::Solid,
            ));
            paint_pill("● ready", status_origin, green.opacity(0.92), Color::BLACK, mask, window);
        }
        CardStatus::Hit(ms) => {
            window.paint_quad(quad(
                b.dilate(px(3.0)),
                px(19.0),
                green.opacity(0.14),
                px(3.0),
                green,
                BorderStyle::Solid,
            ));
            paint_pill(
                &format!("+{ms} ms"),
                point(b.right() - px(74.0), b.top() + px(8.0)),
                green,
                Color::BLACK,
                mask,
                window,
            );
        }
        CardStatus::Wasted => {
            window.paint_quad(quad(b, radius, gpui::transparent_black(), px(1.5), coral, BorderStyle::Solid));
            paint_pill("wasted", status_origin, coral.opacity(0.90), Color::WHITE, mask, window);
        }
        CardStatus::Idle => {}
    }

    // Probability % pill at top-left.
    let pct = (card.share * 100.0).round() as u32;
    if pct >= 2 || is_top1 {
        let pill_bg = if is_top1 { purple.opacity(0.92) } else { hsla(192.0 / 360.0, 0.50, 0.16, 0.85) };
        paint_pill(
            &format!("{pct}%"),
            point(b.left() + px(8.0), b.top() + px(8.0)),
            pill_bg,
            Color::WHITE,
            mask,
            window,
        );
    }
}

fn paint_forecast(
    forecast: &Forecast,
    flashes: &[Option<HitFlash>; 4],
    now: Instant,
    mask: Bounds<Pixels>,
    window: &mut Window,
) {
    // 1. Per-card borders & status pills.
    for (idx, card) in forecast.cards.iter().enumerate() {
        paint_forecast_card(*card, idx == 0 && card.share >= 0.05, mask, window);
    }

    // 2. Transient green `+XXX ms` hit flashes (persist ~1.2s even as sheet opens).
    let green = hsla(145.0 / 360.0, 0.78, 0.48, 0.95);
    for flash in flashes.iter().flatten() {
        let elapsed = now.saturating_duration_since(flash.at);
        if elapsed >= HIT_FLASH_DURATION {
            continue;
        }
        let fade = 1.0 - (elapsed.as_secs_f32() / HIT_FLASH_DURATION.as_secs_f32()).clamp(0.0, 1.0);
        let b = Bounds::new(
            point(px(flash.bounds.x as f32), px(flash.bounds.y as f32)),
            size(px(flash.bounds.w as f32), px(flash.bounds.h as f32)),
        );
        window.paint_quad(quad(
            b.dilate(px(3.0)),
            px(19.0),
            green.opacity(0.16 * fade),
            px(3.0),
            green.opacity(fade),
            BorderStyle::Solid,
        ));
        paint_pill(
            &format!("+{} ms", flash.lead_ms),
            point(b.right() - px(74.0), b.top() + px(8.0)),
            green.opacity(fade),
            Color::BLACK,
            mask,
            window,
        );
    }

    if let Some(landing) = forecast.landing {
        paint_landing(landing, window);
    }

    if forecast.trail.len() >= 2 {
        let mut path = PathBuilder::stroke(px(2.0));
        for (i, pt) in forecast.trail.iter().enumerate() {
            let p = point(px(pt.x as f32), px(pt.y as f32));
            if i == 0 {
                path.move_to(p);
            } else {
                path.line_to(p);
            }
        }
        if let Ok(built) = path.build() {
            window.paint_path(built, hsla(192.0 / 360.0, 0.95, 0.62, 0.85));
        }
    }
}

fn sparkline_element(leads_ms: VecDeque<u32>) -> impl IntoElement {
    const HIGH: f32 = 24.0;
    const BAR_W: f32 = 6.0;
    const GAP: f32 = 2.0;
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let max_ms = leads_ms.iter().copied().fold(250, u32::max) as f32;
            let good = hsla(145.0 / 360.0, 0.78, 0.50, 0.95);
            let miss = hsla(4.0 / 360.0, 0.85, 0.58, 0.95);
            for (i, val) in leads_ms.iter().map(|lead_ms| *lead_ms as f32).enumerate() {
                let x = bounds.left() + px(i as f32 * (BAR_W + GAP));
                let (h, color) =
                    if val > 0.0 { (((val / max_ms).clamp(0.15, 1.0) * HIGH).max(4.0), good) } else { (3.0, miss) };
                let bar = Bounds::new(point(x, bounds.bottom() - px(h)), size(px(BAR_W), px(h)));
                window.paint_quad(fill(bar, color).corner_radii(px(2.0)));
            }
        },
    )
    .w(px(24.0 * (BAR_W + GAP) - GAP))
    .h(px(HIGH))
}

impl Render for PreheatOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let held_bytes = self.store.read(cx).preheat_held_bytes();
        let preheat = cx.default_global::<Preheat>();
        let (forecast, flashes) = (preheat.engine.forecast(), preheat.hit_flashes);
        let has_live_flash = flashes.iter().flatten().any(|f| now.saturating_duration_since(f.at) < HIT_FLASH_DURATION);
        if has_live_flash {
            let own = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = own.update(cx, |_, cx| cx.notify());
            });
        }

        let (tally, hold) = (forecast.tally.clone(), forecast.hold);
        let total_clicks = tally.hits + tally.misses;
        let hit_pct: SharedString = if total_clicks == 0 {
            "–".into()
        } else {
            format!("{:.1}%", 100.0 * f64::from(tally.hits) / f64::from(total_clicks)).into()
        };
        let shortcut = if cfg!(target_os = "macos") { "⌥⌘P" } else { "Ctrl+Alt+P" };
        let quiet = gpui::white().opacity(0.6);
        let row = |label: &'static str, value: SharedString| {
            div()
                .flex()
                .justify_between()
                .gap(px(12.0))
                .child(div().flex_none().text_color(quiet).child(label))
                .child(div().truncate().child(value))
        };
        let rule = || div().h(px(1.0)).my(px(6.0)).bg(gpui::white().opacity(0.12));

        let overlay_canvas = canvas(
            |_, _, _| {},
            move |_bounds, (), window, _| {
                let mask = Bounds::new(Point::default(), window.viewport_size());
                paint_forecast(&forecast, &flashes, now, mask, window);
            },
        )
        .absolute()
        .inset_0();

        let hud_card = div()
            .absolute()
            .left(px(16.0))
            .bottom(px(16.0))
            .w(px(222.0))
            .p(px(14.0))
            .rounded(px(18.0))
            .bg(gpui::black().opacity(0.80))
            .border_1()
            .border_color(gpui::white().opacity(0.12))
            .font(Font { features: uiui::text::tabular(), weight: FontWeight::MEDIUM, ..uiui::font() })
            .text_size(px(12.0))
            .line_height(px(18.0))
            .text_color(gpui::white().opacity(0.95))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("preheat"))
                    .child(div().text_color(quiet).child(shortcut)),
            )
            .child(rule())
            .child(row("Hits", format!("{} ({hit_pct})", tally.hits).into()))
            .child(row("Misses", tally.misses.to_string().into()))
            .child(row("Wasted", tally.wasted.to_string().into()))
            .child(row("Head start", format!("{} ms", tally.last_lead_ms).into()))
            .child(row("Held", format_kb(held_bytes)))
            .child(row("On hold", hold.map_or("No", Hold::as_str).into()))
            .child(div().pt(px(8.0)).child(sparkline_element(tally.leads_ms)));

        div().absolute().inset_0().child(overlay_canvas).child(hud_card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sample_title(id: &str) -> Rc<Title> {
        Rc::new(Title { id: id.into(), name: id.into(), ..Title::of_file(Path::new("x.mkv")) })
    }

    #[test]
    fn title_target_id_is_deterministic_and_nonzero() {
        let a = title_target_id("tt0133093");
        let b = title_target_id("tt0133093");
        let c = title_target_id("tt0234215");
        assert_eq!(a, b);
        assert_ne!(a, 0);
        assert_ne!(a, c);
        assert_ne!(title_target_id(""), 0);
    }

    #[test]
    fn each_frame_starts_without_cards() {
        let mut preheat = Preheat::default();
        let viewport = Bounds::new(Point::default(), size(px(1280.0), px(820.0)));
        preheat.frame_ctx = FrameContext {
            active_layer: ActiveLayer::Page,
            is_resizing: false,
            is_focused: true,
            viewport: viewport.size,
        };
        let t0 = Instant::now();
        preheat.begin_paint_frame(t0, None);
        let card_bounds = Bounds::new(point(px(80.0), px(120.0)), size(px(280.0), px(158.0)));
        let title_a = sample_title("tt100");
        preheat.register_card(card_bounds, viewport, &title_a, &[], None);
        assert_eq!(preheat.cards.len(), 1);

        let t1 = t0 + Duration::from_millis(16);
        preheat.begin_paint_frame(t1, None);
        assert!(preheat.cards.is_empty());

        // Off-screen clipped card is ignored.
        let offscreen = Bounds::new(point(px(2000.0), px(120.0)), size(px(280.0), px(158.0)));
        preheat.register_card(offscreen, viewport, &title_a, &[], None);
        assert!(preheat.cards.is_empty());
    }

    #[test]
    fn occlusion_and_sheet_barrier_gate_card_registration() {
        let mut preheat = Preheat::default();
        let viewport = Bounds::new(Point::default(), size(px(1280.0), px(820.0)));
        let bounds = Bounds::new(point(px(240.0), px(200.0)), size(px(260.0), px(146.0)));
        let now = Instant::now();
        let bg_title = sample_title("bg-card");
        let sheet_title = sample_title("sheet-card");

        // Suppressed layer (e.g. player, settings, dialog) rejects all cards.
        preheat.frame_ctx =
            FrameContext { active_layer: ActiveLayer::Suppressed, viewport: viewport.size, ..Default::default() };
        preheat.begin_paint_frame(now, None);
        preheat.register_card(bounds, viewport, &bg_title, &[], None);
        assert!(preheat.cards.is_empty());

        // Sheet layer rejects background cards until `enter_sheet_layer()` barrier runs.
        preheat.frame_ctx =
            FrameContext { active_layer: ActiveLayer::Sheet, viewport: viewport.size, ..Default::default() };
        preheat.begin_paint_frame(now + Duration::from_millis(16), None);
        preheat.register_card(bounds, viewport, &bg_title, &[], None);
        assert!(preheat.cards.is_empty(), "background card must be ignored while sheet is open");

        preheat.enter_sheet_layer();
        preheat.register_card(bounds, viewport, &sheet_title, &[], None);
        assert_eq!(preheat.cards.len(), 1);
        assert_eq!(preheat.cards[0].id, title_target_id("sheet-card"));
    }

    #[gpui::test]
    fn overlay_toggle_defaults_off_and_flips_cleanly(cx: &mut gpui::TestAppContext) {
        let mut window = cx.add_empty_window();
        window.update(|window, cx| {
            assert!(!is_overlay_enabled(cx));
            assert!(toggle_overlay(window, cx));
            assert!(is_overlay_enabled(cx));
            assert!(!toggle_overlay(window, cx));
            assert!(!is_overlay_enabled(cx));
        });
    }

    fn anime(id: &str) -> Rc<Title> {
        Rc::new(Title { id: id.into(), anime: true, ..Title::of_file(Path::new("x.mkv")) })
    }

    /// Two cards that can be focused, with a store that finds nothing and reaches nobody.
    fn with_a_store(
        name: &str,
        cx: &mut gpui::TestAppContext,
        run: impl FnOnce(
            &Entity<Store>,
            &mut dyn FnMut(&Rc<Title>, &mut gpui::VisualTestContext),
            &mut gpui::VisualTestContext,
        ),
    ) {
        let root = std::env::temp_dir().join(format!("polarity-preheat-{name}-{}", std::process::id()));
        let folders = polarity_backend::folders::Folders::under(root.clone());
        let backend =
            polarity_backend::backend::Backend::open(folders, polar_app::ArcSecretStore::unavailable()).unwrap();
        let mut cx = cx.add_empty_window();
        let store = cx.update(|_, cx| cx.new(|cx| Store::new(backend, None, cx)));
        let art = ["http://127.0.0.1:9/art.jpg".to_owned()];
        let own = store.clone();
        let mut focus = move |title: &Rc<Title>, cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                on_focus_card(title, &art, None, &focus, &own, window, cx);
            });
        };
        run(&store, &mut focus, &mut cx);
        drop((focus, store));
        std::fs::remove_dir_all(root).ok();
    }

    fn has_load(title: &Title, cx: &mut gpui::VisualTestContext) -> bool {
        cx.update(|_, cx| cx.default_global::<Preheat>().loads.contains_key(&title_target_id(&title.id)))
    }

    #[gpui::test]
    fn the_keyboard_loads_the_card_it_rests_on_and_none_on_the_way(cx: &mut gpui::TestAppContext) {
        with_a_store("rest", cx, |_, focus, cx| {
            let (passed, rested) = (anime("anilist:9999991"), anime("anilist:9999992"));
            focus(&passed, cx);
            cx.executor().advance_clock(Duration::from_millis(100));
            focus(&rested, cx);
            cx.executor().advance_clock(Duration::from_millis(100));
            assert!(!has_load(&passed, cx) && !has_load(&rested, cx));
            cx.executor().advance_clock(Duration::from_millis(60));
            assert!(!has_load(&passed, cx) && has_load(&rested, cx));
        });
    }

    #[gpui::test]
    fn a_load_the_store_puts_off_is_asked_for_again(cx: &mut gpui::TestAppContext) {
        with_a_store("later", cx, |store, focus, cx| {
            let title = anime("anilist:9999993");
            focus(&title, cx);
            cx.executor().advance_clock(Duration::from_millis(100));
            // The window changes its size, for which the store stops all loads for a moment.
            for width in [900.0, 910.0] {
                store.update(cx, |store, cx| store.set_viewport(size(px(width), px(700.0)), 1.0, cx));
            }
            cx.executor().advance_clock(Duration::from_millis(60));
            assert!(!has_load(&title, cx));
            cx.executor().advance_clock(Duration::from_millis(150));
            assert!(has_load(&title, cx));
        });
    }

    /// One card in a window, painted the way the shell does it.
    struct Page {
        store: Entity<Store>,
        title: Rc<Title>,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let title = self.title.clone();
            let card = canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| {
                    let art = ["http://127.0.0.1:9/art.jpg".to_owned()];
                    register_painted_card(bounds, window.content_mask().bounds, &title, &art, None, cx);
                },
            );
            div()
                .size_full()
                .child(capture_canvas(self.store.clone()))
                .child(card.absolute().left(px(600.0)).top(px(200.0)).w(px(280.0)).h(px(160.0)))
        }
    }

    #[gpui::test]
    fn the_mouse_loads_the_card_it_goes_to_and_a_scroll_stops_that(cx: &mut gpui::TestAppContext) {
        with_a_store("mouse", cx, |store, _, cx| {
            for scrolls in [false, true] {
                let title = anime(if scrolls { "anilist:9999994" } else { "anilist:9999995" });
                let page = Page { store: store.clone(), title: title.clone() };
                cx.update(|window, cx| {
                    window.replace_root(cx, |_, _| page);
                });
                cx.run_until_parked();
                for step in 0..=50 {
                    let part = step as f32 / 50.0;
                    let x = 100.0 + 640.0 * part * part * (3.0 - 2.0 * part);
                    if scrolls && step % 10 == 0 {
                        let delta = gpui::ScrollDelta::Pixels(point(px(0.0), px(-40.0)));
                        cx.simulate_event(ScrollEvent {
                            position: point(px(x), px(280.0)),
                            delta,
                            ..Default::default()
                        });
                    }
                    cx.simulate_mouse_move(point(px(x), px(280.0)), None, gpui::Modifiers::default());
                    cx.executor().advance_clock(Duration::from_millis(8));
                }
                assert_eq!(has_load(&title, cx), !scrolls);
                cx.executor().advance_clock(Duration::from_secs(1));
            }
        });
    }

    #[test]
    fn only_a_run_of_late_frames_counts_as_slow() {
        let mut preheat = Preheat::default();
        let mut now = Instant::now();
        let mut frame = |preheat: &mut Preheat, gap_ms| {
            now += Duration::from_millis(gap_ms);
            preheat.begin_paint_frame(now, None);
            now
        };
        for gap_ms in [16, 16, 40, 16, 40, 40] {
            let now = frame(&mut preheat, gap_ms);
            assert!(!preheat.has_slow_frames(now));
        }
        let now = frame(&mut preheat, 40);
        assert!(preheat.has_slow_frames(now));
        assert!(!preheat.has_slow_frames(now + Duration::from_millis(200)), "a page at rest is not slow");
        let now = frame(&mut preheat, 16);
        assert!(!preheat.has_slow_frames(now));
    }
}
