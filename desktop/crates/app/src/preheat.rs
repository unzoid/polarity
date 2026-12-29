//! Global GPUI Preheat controller, per-frame painted card registry, and toggleable visual overlay HUD.
//!
//! Zero-cost when overlay is OFF: never calls `cx.notify()` synchronously inside `MouseMoveEvent`,
//! never allocates overlay geometry, and never calls `PreheatEngine::visual_forecast()`.
//! When overlay is ON (`Ctrl+Alt+P` / `Cmd+Alt+P`), repaints are strictly coalesced to at most one
//! VSync-aligned `window.on_next_frame(...)` on the standalone `PreheatOverlay` leaf view.

use crate::design::{HEADER_LOGO, header, paragraph, text_at};
use crate::scroll::ways;
use crate::store::{PreheatSlotStatus, Store};
use gpui::{
    App, BorderStyle, Bounds, Context, Entity, Font, FontWeight, Global, Hsla, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, PathBuilder, Pixels, Point, ScrollEvent, SharedString, Size, WeakEntity, Window,
    canvas, div, fill, hsla, point, prelude::*, px, quad, size,
};
use polarity_backend::title::Title;
use polarity_preheat::{
    Action, CardStatus, Ellipse2D, ForecastCard, InputFrame, MAX_TARGETS, PreheatConfig, PreheatEngine, Rect,
    ScrollInput, SuppressReason, Target, TargetId, Tier, Vec2, VisualForecast,
};
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::color::Color;
use uiui::text::TextStyle;

/// Speculative decoded BGRA RAM budget matching `Store` (`12 MiB` macOS, `24 MiB` other).
const PREHEAT_RAM_BUDGET: usize = if cfg!(target_os = "macos") { 12 << 20 } else { 24 << 20 };
/// Cards entering the viewport within this window after a scroll are marked `newly_revealed`.
const RECENT_SCROLL_WINDOW_S: f64 = 0.45;
/// Unclicked speculative preheats older than this are expired (`on_preheat_expired`).
const EXPIRE_UNCLICKED_S: f64 = 5.0;
/// Minimum elapsed duration before a canceled T1/T2 preheat counts as wasted network/decode work.
const WASTED_MIN_ELAPSED_MS: u128 = 150;
/// How long a green `+XXX ms` hit flash lingers in the overlay after clicking a preheated card.
const HIT_FLASH_DURATION: Duration = Duration::from_millis(1200);
/// Segments used to tessellate the rotated 2D landing covariance ellipse.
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

/// Painted clickable card entry captured for the current `paint_gen`.
#[derive(Clone)]
struct PaintedCard {
    id: TargetId,
    title: Rc<Title>,
    art: Vec<String>,
    logo: Option<String>,
    bounds: Rect,
    is_anilist_only: bool,
    newly_revealed: bool,
    paint_gen: u64,
}

#[derive(Clone, Copy, Debug)]
struct PreheatedSlot {
    started_at: Instant,
    tier: Tier,
    reached_ready: bool,
}

#[derive(Clone, Copy, Debug)]
struct HitFlash {
    bounds: Rect,
    saved_ms: u32,
    at: Instant,
}

/// Global Preheat controller owned by the GPUI `App`.
pub struct Preheat {
    engine: PreheatEngine,
    epoch: Instant,
    paint_gen: u64,
    accepting_cards: bool,
    frame_ctx: FrameContext,
    cards: Vec<PaintedCard>,
    prev_ids: HashSet<TargetId>,
    curr_ids: HashSet<TargetId>,
    last_scroll_s: f64,
    last_scroll_at: Option<Instant>,
    scroll_vel_px_s: f64,
    last_frame_at: Option<Instant>,
    frame_jank: bool,
    last_housekeeping_s: f64,
    preheated: HashMap<TargetId, PreheatedSlot>,
    last_focused_target: Option<TargetId>,
    hit_flashes: [Option<HitFlash>; 4],
    hit_flash_head: usize,
    overlay_enabled: bool,
    overlay_dirty: bool,
    repaint_scheduled: bool,
    overlay_view: Option<WeakEntity<PreheatOverlay>>,
    target_buf: [Target; MAX_TARGETS],
}

impl Default for Preheat {
    fn default() -> Self {
        Self {
            engine: PreheatEngine::new(PreheatConfig::default()),
            epoch: Instant::now(),
            paint_gen: 0,
            accepting_cards: false,
            frame_ctx: FrameContext::default(),
            cards: Vec::with_capacity(MAX_TARGETS),
            prev_ids: HashSet::with_capacity(MAX_TARGETS),
            curr_ids: HashSet::with_capacity(MAX_TARGETS),
            last_scroll_s: f64::NEG_INFINITY,
            last_scroll_at: None,
            scroll_vel_px_s: 0.0,
            last_frame_at: None,
            frame_jank: false,
            last_housekeeping_s: f64::NEG_INFINITY,
            preheated: HashMap::new(),
            last_focused_target: None,
            hit_flashes: [None; 4],
            hit_flash_head: 0,
            overlay_enabled: false,
            overlay_dirty: false,
            repaint_scheduled: false,
            overlay_view: None,
            target_buf: [Target::default(); MAX_TARGETS],
        }
    }
}

impl Global for Preheat {}

impl Preheat {
    fn now_s(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.epoch).as_secs_f64()
    }

    fn begin_paint_frame(&mut self, now: Instant, refresh_interval: Option<Duration>) {
        if let Some(prev) = self.last_frame_at {
            let dt = now.saturating_duration_since(prev);
            let target = refresh_interval.unwrap_or(Duration::from_micros(16_667));
            // Only flag jank on active interactive frames (ignore long idle pauses > 150 ms).
            self.frame_jank = dt < Duration::from_millis(150) && dt.as_secs_f64() > target.as_secs_f64() * 1.5;
        } else {
            self.frame_jank = false;
        }
        self.last_frame_at = Some(now);
        self.paint_gen = self.paint_gen.wrapping_add(1).max(1);
        std::mem::swap(&mut self.prev_ids, &mut self.curr_ids);
        self.curr_ids.clear();
        self.cards.clear();
        self.accepting_cards = self.frame_ctx.active_layer == ActiveLayer::Page && !self.frame_ctx.is_resizing;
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
        is_anilist_only: bool,
        now: Instant,
    ) {
        if !self.accepting_cards || self.cards.len() >= MAX_TARGETS || bounds.is_empty() {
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
        if !self.curr_ids.insert(id) {
            // Same title already painted in this frame; keep the first foreground occurrence.
            return;
        }
        let now_s = self.now_s(now);
        let newly_revealed = (now_s - self.last_scroll_s) <= RECENT_SCROLL_WINDOW_S && !self.prev_ids.contains(&id);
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
            is_anilist_only,
            newly_revealed,
            paint_gen: self.paint_gen,
        });
    }

    /// Populate stack scratch buffer `self.target_buf[..n]` from freshly painted current-gen cards.
    fn fill_targets(&mut self, store: &Store) -> usize {
        let current_gen = self.paint_gen;
        let mut n = 0usize;
        for card in &self.cards {
            if card.paint_gen != current_gen || n >= MAX_TARGETS {
                continue;
            }
            let (is_cached_t1, is_cached_t2) = store.preheat_is_cached(&card.title, &card.art);
            self.target_buf[n] = Target {
                id: card.id,
                bounds: card.bounds,
                is_anilist_only: card.is_anilist_only,
                is_cached_t1,
                is_cached_t2,
                newly_revealed: card.newly_revealed,
            };
            n += 1;
        }
        n
    }

    fn current_scroll_velocity(&mut self, now: Instant) -> f64 {
        let Some(last) = self.last_scroll_at else {
            self.scroll_vel_px_s = 0.0;
            return 0.0;
        };
        let dt = now.saturating_duration_since(last).as_secs_f64();
        if dt > 0.25 {
            self.scroll_vel_px_s = 0.0;
        } else {
            self.scroll_vel_px_s *= (-dt / 0.09).exp();
        }
        self.scroll_vel_px_s
    }

    fn record_hit_flash(&mut self, bounds: Rect, saved_ms: u32, now: Instant) {
        self.hit_flashes[self.hit_flash_head] = Some(HitFlash { bounds, saved_ms, at: now });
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

fn dispatch_action(action: Action, store: &Entity<Store>, window: &Window, now: Instant, cx: &mut App) {
    let (header_px, logo_px) = header_and_logo_pixels(window);
    match action {
        Action::Trigger { id, tier, .. } => {
            let card_info = cx
                .try_global::<Preheat>()
                .and_then(|p| p.cards.iter().find(|c| c.id == id))
                .map(|c| (c.title.clone(), c.art.clone(), c.logo.clone()));
            let Some((title, art, logo)) = card_info else { return };
            store.update(cx, |store, cx| match tier {
                Tier::None => {}
                Tier::T0Local => store.preheat_t0(&title, cx),
                Tier::T1Warm => store.preheat_t1(id, &title, &art, logo.as_deref(), header_px, cx),
                Tier::T2Commit => store.preheat_t2(id, &title, &art, logo.as_deref(), header_px, logo_px, cx),
            });
            if tier >= Tier::T1Warm {
                let preheat = cx.default_global::<Preheat>();
                preheat
                    .preheated
                    .entry(id)
                    .and_modify(|slot| {
                        if tier > slot.tier {
                            slot.tier = tier;
                        }
                    })
                    .or_insert(PreheatedSlot { started_at: now, tier, reached_ready: false });
            }
        }
        Action::Touch { id, .. } => {
            store.update(cx, |store, _| store.preheat_touch(id));
        }
        Action::Cancel { id, from } => {
            let status_before = store.read(cx).preheat_status(id);
            store.update(cx, |store, _| store.preheat_cancel(id));
            let preheat = cx.default_global::<Preheat>();
            if let Some(slot) = preheat.preheated.remove(&id)
                && from >= Tier::T1Warm
                && (slot.reached_ready
                    || status_before == PreheatSlotStatus::Ready
                    || now.saturating_duration_since(slot.started_at).as_millis() >= WASTED_MIN_ELAPSED_MS)
            {
                let now_s = preheat.now_s(now);
                preheat.engine.on_preheat_expired(id, now_s);
            }
        }
    }
}

fn with_preheat<R>(cx: &mut App, f: impl FnOnce(&mut Preheat, &mut App) -> R) -> R {
    if !cx.has_global::<Preheat>() {
        cx.set_global(Preheat::default());
    }
    cx.update_global::<Preheat, R>(f)
}

/// Sync `Store::preheat_status` -> `PreheatEngine::set_card_ready` and expire stale unclicked preheats.
fn sync_store_statuses(store: &Entity<Store>, now: Instant, cx: &mut App) {
    let expired_ids = with_preheat(cx, |preheat, cx| {
        if preheat.preheated.is_empty() {
            return Vec::new();
        }
        let now_s = preheat.now_s(now);
        let do_housekeeping = (now_s - preheat.last_housekeeping_s) >= 0.25;
        if do_housekeeping {
            preheat.last_housekeeping_s = now_s;
        }

        let store_ref = store.read(cx);
        let mut expired = Vec::new();
        for (&id, slot) in &mut preheat.preheated {
            if !slot.reached_ready && store_ref.preheat_status(id) == PreheatSlotStatus::Ready {
                slot.reached_ready = true;
                preheat.engine.set_card_ready(id);
                if preheat.overlay_enabled {
                    preheat.overlay_dirty = true;
                }
            }
            if do_housekeeping
                && now.saturating_duration_since(slot.started_at).as_secs_f64() >= EXPIRE_UNCLICKED_S
                && !preheat.curr_ids.contains(&id)
            {
                expired.push(id);
            }
        }
        for &id in &expired {
            if preheat.preheated.remove(&id).is_some() {
                preheat.engine.on_preheat_expired(id, now_s);
                if preheat.overlay_enabled {
                    preheat.overlay_dirty = true;
                }
            }
        }
        expired
    });

    if !expired_ids.is_empty() {
        store.update(cx, |store, _| {
            for id in expired_ids {
                store.preheat_cancel(id);
            }
        });
    }
}

fn handle_mouse_move(event: &MouseMoveEvent, store: &Entity<Store>, window: &mut Window, cx: &mut App) {
    let now = cx.background_executor().now();
    sync_store_statuses(store, now, cx);

    let actions = with_preheat(cx, |preheat, cx| {
        let store_ref = store.read(cx);
        let held_bytes = store_ref.preheat_held_bytes();
        let decoder_headroom = store_ref.backend.pictures.decoder_headroom() as u32;
        let is_rate_limited = store_ref.backend.catalog.is_rate_limited();
        let is_resizing = store_ref.is_resizing();

        let now_s = preheat.now_s(now);
        let scroll_vel = preheat.current_scroll_velocity(now);
        let ctx = preheat.frame_ctx;
        let is_occluded = ctx.active_layer == ActiveLayer::Suppressed;
        let n = if is_occluded || is_resizing { 0 } else { preheat.fill_targets(store_ref) };

        let frame = InputFrame {
            now_s,
            viewport_w: f64::from(f32::from(ctx.viewport.width)),
            viewport_h: f64::from(f32::from(ctx.viewport.height)),
            is_resizing,
            is_occluded,
            is_focused: ctx.is_focused,
            button_held: event.pressed_button.is_some(),
            scroll_velocity_px_s: scroll_vel,
            visible_loading_count: 0,
            decoder_headroom,
            spec_ram_ratio: held_bytes as f64 / PREHEAT_RAM_BUDGET as f64,
            is_rate_limited,
            frame_jank: preheat.frame_jank,
            held_bytes,
        };
        let pos = Vec2::new(f64::from(f32::from(event.position.x)), f64::from(f32::from(event.position.y)));
        let out = preheat.engine.on_mouse_move(pos, &frame, &preheat.target_buf[..n]);
        (out.actions, out.action_len)
    });

    for action in actions.0[..actions.1].iter().copied().flatten() {
        dispatch_action(action, store, window, now, cx);
    }

    if is_overlay_enabled(cx) {
        schedule_overlay_repaint(window, cx);
    }
}

fn handle_mouse_down(event: &MouseDownEvent, store: &Entity<Store>, window: &mut Window, cx: &mut App) {
    if event.button != MouseButton::Left {
        return;
    }
    let now = cx.background_executor().now();
    let action = with_preheat(cx, |preheat, cx| {
        let store_ref = store.read(cx);
        let is_resizing = store_ref.is_resizing();
        if preheat.frame_ctx.active_layer == ActiveLayer::Suppressed || is_resizing {
            return None;
        }
        let n = preheat.fill_targets(store_ref);
        let now_s = preheat.now_s(now);
        let pos = Vec2::new(f64::from(f32::from(event.position.x)), f64::from(f32::from(event.position.y)));
        preheat.engine.on_mouse_down(pos, now_s, &preheat.target_buf[..n])
    });
    if let Some(action) = action {
        dispatch_action(action, store, window, now, cx);
        if is_overlay_enabled(cx) {
            schedule_overlay_repaint(window, cx);
        }
    }
}

fn handle_mouse_exit(store: &Entity<Store>, window: &mut Window, cx: &mut App) {
    let now = cx.background_executor().now();
    let (actions, len) = {
        let preheat = cx.default_global::<Preheat>();
        let now_s = preheat.now_s(now);
        let out = preheat.engine.on_mouse_exit(now_s);
        (out.actions, out.action_len)
    };
    for action in actions[..len].iter().copied().flatten() {
        dispatch_action(action, store, window, now, cx);
    }
    if is_overlay_enabled(cx) {
        schedule_overlay_repaint(window, cx);
    }
}

fn handle_scroll(event: &ScrollEvent, window: &mut Window, cx: &mut App) {
    let now = cx.background_executor().now();
    let ([dx, dy], exact) = ways(&event.delta);
    let preheat = cx.default_global::<Preheat>();
    let now_s = preheat.now_s(now);
    let dt = preheat
        .last_scroll_at
        .map_or(0.016, |prev| now.saturating_duration_since(prev).as_secs_f64().clamp(0.008, 0.1));
    let inst_vel = dx.hypot(dy) / dt;
    preheat.scroll_vel_px_s = 0.5 * preheat.scroll_vel_px_s + 0.5 * inst_vel;
    preheat.last_scroll_at = Some(now);
    preheat.last_scroll_s = now_s;
    preheat.engine.on_scroll(ScrollInput {
        now_s,
        delta_x: dx,
        delta_y: dy,
        is_precise: exact,
        is_touch: false,
        scroll_velocity_px_s: preheat.scroll_vel_px_s,
    });
    if preheat.overlay_enabled {
        schedule_overlay_repaint(window, cx);
    }
}

/// Zero-paint root capture canvas mounted first in `Shell::render`.
/// Advances `paint_gen` at the start of every paint pass and installs `DispatchPhase::Capture`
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
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase.capture() {
                    handle_scroll(event, window, cx);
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
    store: &Entity<Store>,
    cx: &mut App,
) {
    let now = cx.background_executor().now();
    let is_anilist_only = store.read(cx).backend.catalog.is_anilist_only(title);
    cx.default_global::<Preheat>().register_card(bounds, mask, title, art, logo, is_anilist_only, now);
}

/// Forward keyboard/gamepad focus moves on clickable title cards into `PreheatEngine::on_focus_move`.
pub fn on_focus_card(
    title: &Rc<Title>,
    art: &[String],
    logo: Option<&str>,
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut App,
) {
    let id = title_target_id(&title.id);
    let now = cx.background_executor().now();
    let action = {
        let preheat = cx.default_global::<Preheat>();
        if preheat.frame_ctx.active_layer == ActiveLayer::Suppressed || preheat.last_focused_target == Some(id) {
            return;
        }
        preheat.last_focused_target = Some(id);
        let now_s = preheat.now_s(now);
        preheat.engine.on_focus_move(id, now_s)
    };
    if let Some(action) = action {
        // Ensure focused card metadata is available for dispatch even before its next paint pass.
        if !cx.default_global::<Preheat>().cards.iter().any(|c| c.id == id) {
            let is_anilist_only = store.read(cx).backend.catalog.is_anilist_only(title);
            let preheat = cx.default_global::<Preheat>();
            if preheat.cards.len() < MAX_TARGETS {
                preheat.cards.push(PaintedCard {
                    id,
                    title: title.clone(),
                    art: art.to_vec(),
                    logo: logo.map(str::to_owned),
                    bounds: Rect::default(),
                    is_anilist_only,
                    newly_revealed: false,
                    paint_gen: preheat.paint_gen,
                });
            }
        }
        dispatch_action(action, store, window, now, cx);
        if is_overlay_enabled(cx) {
            schedule_overlay_repaint(window, cx);
        }
    }
}

/// Ground-truth click/open feedback hook invoked from `Shell::go` (`Go::Title`, `Go::Resume`, `Go::Play`).
pub fn on_click_title(title: &Rc<Title>, store: &Entity<Store>, window: &mut Window, cx: &mut App) {
    if title.is_file() {
        return;
    }
    let id = title_target_id(&title.id);
    let now = cx.background_executor().now();
    let status = store.read(cx).preheat_status(id);
    let (t1_cached, t2_cached) = store.read(cx).preheat_is_cached(title, &title.wide);

    let overlay_on = {
        let preheat = cx.default_global::<Preheat>();
        let now_s = preheat.now_s(now);
        let slot = preheat.preheated.remove(&id);
        let saved_ms = match slot {
            Some(slot) => {
                let lead_ms = now.saturating_duration_since(slot.started_at).as_millis() as u32;
                match (status, t2_cached || t1_cached) {
                    (PreheatSlotStatus::Ready, _) | (_, true) => lead_ms.clamp(20, 650),
                    (PreheatSlotStatus::Fetching, false) => lead_ms.clamp(12, 500),
                    (PreheatSlotStatus::Idle, false) => lead_ms.clamp(15, 400),
                }
            }
            None => 0,
        };
        if saved_ms > 0
            && let Some(bounds) = preheat.cards.iter().find(|c| c.id == id).map(|c| c.bounds)
        {
            preheat.record_hit_flash(bounds, saved_ms, now);
        }
        preheat.engine.on_click_outcome(id, now_s, saved_ms);
        preheat.overlay_enabled
    };

    if overlay_on {
        schedule_overlay_repaint(window, cx);
    }
}

/// Standalone leaf view mounted ONLY while the Preheat Overlay is toggled ON (`Ctrl+Alt+P` / `Cmd+Alt+P`).
pub struct PreheatOverlay;

impl PreheatOverlay {
    pub fn new(cx: &mut Context<Self>) -> Self {
        set_overlay_view(Some(cx.weak_entity()), cx);
        Self
    }
}

impl Drop for PreheatOverlay {
    fn drop(&mut self) {}
}

fn format_saved(ms: u64) -> SharedString {
    if ms < 1000 { format!("{ms} ms").into() } else { format!("{:.2} s", ms as f64 / 1000.0).into() }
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

fn paint_ellipse(ellipse: Ellipse2D, window: &mut Window) {
    let (cos_a, sin_a) = (ellipse.angle_rad.cos(), ellipse.angle_rad.sin());
    let mut fill_path = PathBuilder::fill();
    let mut stroke_path = PathBuilder::stroke(px(1.5));
    for i in 0..=ELLIPSE_SEGMENTS {
        let theta = TAU * (i as f64 / ELLIPSE_SEGMENTS as f64);
        let lx = ellipse.semi_major * theta.cos();
        let ly = ellipse.semi_minor * theta.sin();
        let wx = ellipse.cx + lx * cos_a - ly * sin_a;
        let wy = ellipse.cy + lx * sin_a + ly * cos_a;
        let pt = point(px(wx as f32), px(wy as f32));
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
    } else if card.prob >= 0.02 {
        window.paint_quad(quad(b, radius, gpui::transparent_black(), px(1.5), teal, BorderStyle::Solid));
    }

    // Status-specific outer ring & top-right status pill.
    let status_origin = point(b.right() - px(68.0), b.top() + px(8.0));
    match card.status {
        CardStatus::Fetching => {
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
        CardStatus::HitSaved(ms) => {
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
    let pct = (card.prob * 100.0).round() as u32;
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

fn paint_visual_forecast(
    vf: &VisualForecast,
    flashes: &[Option<HitFlash>; 4],
    now: Instant,
    mask: Bounds<Pixels>,
    window: &mut Window,
) {
    // 1. Per-card borders & status pills.
    for (idx, card) in vf.cards[..vf.card_len].iter().flatten().enumerate() {
        paint_forecast_card(*card, idx == 0 && card.prob >= 0.05, mask, window);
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
            &format!("+{} ms", flash.saved_ms),
            point(b.right() - px(74.0), b.top() + px(8.0)),
            green.opacity(fade),
            Color::BLACK,
            mask,
            window,
        );
    }

    // 3. Rotated translucent 2D landing covariance ellipse.
    if let Some(ellipse) = vf.landing {
        paint_ellipse(ellipse, window);
    }

    // 4. Observed cursor trail polyline (solid cyan).
    if vf.trail_len >= 2 {
        let mut path = PathBuilder::stroke(px(2.0));
        for (i, pt) in vf.trail[..vf.trail_len].iter().enumerate() {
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

    // 5. 8 glowing forward curved predicted waypoints.
    for (i, pt) in vf.waypoints[..vf.waypoints_len].iter().enumerate() {
        let alpha = 0.92 - (i as f32) * 0.08;
        let outer_r = 6.5 - (i as f32) * 0.35;
        let inner_r = 3.0 - (i as f32) * 0.12;
        let cx = pt.x as f32;
        let cy = pt.y as f32;
        let outer = Bounds::new(point(px(cx - outer_r), px(cy - outer_r)), size(px(outer_r * 2.0), px(outer_r * 2.0)));
        let inner = Bounds::new(point(px(cx - inner_r), px(cy - inner_r)), size(px(inner_r * 2.0), px(inner_r * 2.0)));
        window.paint_quad(fill(outer, hsla(192.0 / 360.0, 0.95, 0.62, 0.24 * alpha)).corner_radii(px(outer_r)));
        window.paint_quad(fill(inner, hsla(192.0 / 360.0, 0.98, 0.72, alpha)).corner_radii(px(inner_r)));
    }
}

fn sparkline_element(bars: [f32; 24], len: usize) -> impl IntoElement {
    const HIGH: f32 = 24.0;
    const BAR_W: f32 = 6.0;
    const GAP: f32 = 2.0;
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            if len == 0 {
                return;
            }
            let max_ms = bars[..len].iter().copied().fold(250.0_f32, f32::max);
            let good = hsla(145.0 / 360.0, 0.78, 0.50, 0.95);
            let miss = hsla(4.0 / 360.0, 0.85, 0.58, 0.95);
            for (i, &val) in bars[..len].iter().enumerate() {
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
        let (vf, flashes) = {
            let preheat = cx.default_global::<Preheat>();
            (preheat.engine.visual_forecast(), preheat.hit_flashes)
        };
        let has_live_flash = flashes.iter().flatten().any(|f| now.saturating_duration_since(f.at) < HIT_FLASH_DURATION);
        if has_live_flash {
            let own = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = own.update(cx, |_, cx| cx.notify());
            });
        }

        let hud = vf.hud;
        let total_clicks = hud.hits + hud.misses;
        let hit_pct: SharedString = if total_clicks == 0 {
            "–".into()
        } else {
            format!("{:.1}%", 100.0 * f64::from(hud.hits) / f64::from(total_clicks)).into()
        };
        let device_str = match hud.device {
            polarity_preheat::DeviceClass::Mouse => "Mouse",
            polarity_preheat::DeviceClass::Trackpad => "Trackpad",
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
                paint_visual_forecast(&vf, &flashes, now, mask, window);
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
                    .child(div().text_color(quiet).child(format!("{device_str} · {shortcut}"))),
            )
            .child(rule())
            .child(row("Hits", format!("{} ({hit_pct})", hud.hits).into()))
            .child(row("Misses", hud.misses.to_string().into()))
            .child(row("Wasted", hud.wasted.to_string().into()))
            .child(row(
                "Saved",
                format!("{} / {}", format_saved(u64::from(hud.saved_last_ms)), format_saved(hud.saved_total_ms)).into(),
            ))
            .child(row("Held", format_kb(hud.held_bytes)))
            .child(row("Regime", hud.regime.as_str().into()))
            .child(row("Suppressed", hud.suppressed.map_or("None", SuppressReason::as_str).into()))
            .child(div().pt(px(8.0)).child(sparkline_element(hud.sparkline, hud.sparkline_len)));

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
    fn paint_gen_filters_stale_cards_and_resets_every_frame() {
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
        let gen1 = preheat.paint_gen;
        let card_bounds = Bounds::new(point(px(80.0), px(120.0)), size(px(280.0), px(158.0)));
        let title_a = sample_title("tt100");
        preheat.register_card(card_bounds, viewport, &title_a, &[], None, false, t0);
        assert_eq!(preheat.cards.len(), 1);
        assert_eq!(preheat.cards[0].paint_gen, gen1);

        // Next frame without repainting `title_a`: stale card is cleared and `paint_gen` advances.
        let t1 = t0 + Duration::from_millis(16);
        preheat.begin_paint_frame(t1, None);
        assert!(preheat.paint_gen > gen1);
        assert!(preheat.cards.is_empty());

        // Off-screen clipped card is ignored.
        let offscreen = Bounds::new(point(px(2000.0), px(120.0)), size(px(280.0), px(158.0)));
        preheat.register_card(offscreen, viewport, &title_a, &[], None, false, t1);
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
        preheat.register_card(bounds, viewport, &bg_title, &[], None, false, now);
        assert!(preheat.cards.is_empty());

        // Sheet layer rejects background cards until `enter_sheet_layer()` barrier runs.
        preheat.frame_ctx =
            FrameContext { active_layer: ActiveLayer::Sheet, viewport: viewport.size, ..Default::default() };
        preheat.begin_paint_frame(now + Duration::from_millis(16), None);
        preheat.register_card(bounds, viewport, &bg_title, &[], None, false, now);
        assert!(preheat.cards.is_empty(), "background card must be ignored while sheet is open");

        preheat.enter_sheet_layer();
        preheat.register_card(bounds, viewport, &sheet_title, &[], None, false, now);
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

    #[test]
    fn scroll_marks_newly_revealed_cards_and_clears_when_stale() {
        let mut preheat = Preheat::default();
        let viewport = Bounds::new(Point::default(), size(px(1280.0), px(820.0)));
        preheat.frame_ctx =
            FrameContext { active_layer: ActiveLayer::Page, viewport: viewport.size, ..Default::default() };
        let t0 = preheat.epoch;
        preheat.begin_paint_frame(t0, None);
        let card_a = sample_title("card-a");
        let card_b = sample_title("card-b");
        let bounds_a = Bounds::new(point(px(60.0), px(120.0)), size(px(260.0), px(146.0)));
        let bounds_b = Bounds::new(point(px(340.0), px(120.0)), size(px(260.0), px(146.0)));
        preheat.register_card(bounds_a, viewport, &card_a, &[], None, false, t0);
        assert!(!preheat.cards[0].newly_revealed);

        // Simulate a scroll at t0 + 100ms, then paint frame revealing `card-b` at t0 + 140ms.
        preheat.last_scroll_s = 0.10;
        let t1 = t0 + Duration::from_millis(140);
        preheat.begin_paint_frame(t1, None);
        preheat.register_card(bounds_a, viewport, &card_a, &[], None, false, t1);
        preheat.register_card(bounds_b, viewport, &card_b, &[], None, false, t1);
        assert_eq!(preheat.cards.len(), 2);
        assert!(!preheat.cards[0].newly_revealed, "already-visible card is not newly revealed");
        assert!(preheat.cards[1].newly_revealed, "card appearing right after scroll must be newly_revealed");
    }
}
