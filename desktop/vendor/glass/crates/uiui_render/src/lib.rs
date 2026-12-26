//! UiUi's layers, drawn on the GPU inside a GPUI frame.
//!
//! A [`layer::Layer`] tree describes the picture, [`paint`] puts it into the frame GPUI is painting.

pub mod color;
pub mod filter;
pub mod geometry;
pub mod glass;
pub mod layer;

#[cfg(target_os = "windows")]
mod d3d11;
mod field;
mod frame;
mod order;
#[cfg(any(not(target_os = "windows"), feature = "wgpu"))]
mod wgpu;
#[cfg(target_os = "macos")]
pub use wgpu::prepare_first_window;

use crate::color::Color;
use crate::frame::{Area, Frame};
use crate::geometry::{Affine, Rect};
use crate::layer::{Capture, Glyph, Layer};
use gpui::{Bounds, ContentMask, Pixels, Point, Window, WindowId};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
#[cfg(target_os = "windows")]
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

/// Registers a callback invoked after idle GPU resource reclamation completes
/// (for example, to purge allocator pages once `wgpu` retires idle resources).
pub fn set_idle_reclaim_hook(hook: fn()) {
    #[cfg(any(not(target_os = "windows"), feature = "wgpu"))]
    gpui_renderer_wgpu::set_idle_reclaim_hook(hook);
    #[cfg(all(target_os = "windows", not(feature = "wgpu")))]
    let _ = hook;
}

/// Draws `root` above everything `window` painted so far. `origin` is that of the superlayer's
/// points, and nothing outside of `visible` is drawn or read. It fades with the element it is painted by.
pub fn paint(root: &Layer, origin: Point<Pixels>, visible: Bounds<Pixels>, window: &mut Window) {
    let scale = window.scale_factor();
    let to_pixels = |bounds| to_pixels(bounds, scale);
    let shown = Area::around(to_pixels(visible).intersection(to_pixels(window.content_mask().bounds)));
    let opacity = window.element_opacity();
    if shown.is_empty() || opacity <= 0.0 {
        return;
    }
    let [x, y] = [origin.x, origin.y].map(|v| f64::from((f32::from(v) * scale).round()));
    let size = window.viewport_size();
    let window_size = [size.width, size.height].map(|side| (f32::from(side) * scale).round() as u32);
    let placement = Affine::translation(x, y).after(Affine::scale(scale.into(), scale.into()));
    let mut glyphs = |glyph: &Glyph, variant: u8, fineness: u8| {
        let size = gpui::px(glyph.size as f32);
        let variant = gpui::point(variant, 0);
        let scale = scale * f32::from(fineness);
        window.glyph_tile(glyph.font, glyph.id, size, variant, scale, glyph.is_emoji).ok().flatten()
    };
    let own = window.window_handle().window_id();
    let below = BELOW.with_borrow(|below| below.as_ref().filter(|(id, _)| *id == own).and_then(|(_, below)| below.upgrade()));
    let frame = frame::build(
        root,
        placement,
        window_size,
        shown,
        scale.into(),
        GROUND.get(),
        below,
        f64::from(opacity),
        &mut glyphs,
    );
    if frame.is_clear {
        CLEAR.set(CLEAR.get() + 1);
    }
    let touched = frame.touched();
    if touched.is_empty() {
        return;
    }
    // What lies apart can be drawn at the same time, so GPUI learns no more than what is touched.
    let edge = |side: i32| gpui::px(side as f32 / scale);
    let bounds = Bounds::from_corners(
        gpui::point(edge(touched.left), edge(touched.top)),
        gpui::point(edge(touched.right), edge(touched.bottom)),
    );
    window.paint_render_pass(bounds, Rc::new(LayerPass { frame, visible: shown }));
}

fn to_pixels(bounds: Bounds<Pixels>, scale: f32) -> Rect {
    let [left, top, right, bottom] = [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()];
    let [left, top, right, bottom] = [left, top, right, bottom].map(|edge| f64::from(f32::from(edge) * scale));
    Rect::from_edges(left, top, right, bottom)
}

thread_local! {
    static GROUND: Cell<Option<Color>> = const { Cell::new(None) };
    static CLEAR: Cell<u64> = const { Cell::new(0) };
    /// Only borrowed. What it holds of the graphics must not be let go as late as this is.
    static BELOW: RefCell<Option<(WindowId, Weak<dyn Below>)>> = const { RefCell::new(None) };
}

/// The result of `paint`, and whether something it painted shows what is behind it, as glass does.
pub fn sees_behind<R>(paint: impl FnOnce() -> R) -> (R, bool) {
    let before = CLEAR.get();
    let result = paint();
    (result, CLEAR.get() != before)
}

/// What another program draws below the clear parts of a window, so that glass can see it.
pub trait Below {
    /// Which picture is the last one, and what its numbers mean. Only asked while glass is drawn.
    #[cfg(target_os = "windows")]
    fn newest(&self, device: &ID3D11Device) -> Option<(u32, Light)>;

    /// Calls `with` with that picture. `false` when it can't be read now.
    #[cfg(target_os = "windows")]
    fn read(&self, with: &mut dyn FnMut(&ID3D11Texture2D)) -> bool;
}

/// How the numbers of a picture are meant. `white` is that of the window, in candelas per square metre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Light {
    /// As in the window.
    Screen,
    /// HDR10.
    Pq { white: f32 },
    /// Linear, where one is 80 candelas per square metre.
    Linear { white: f32 },
}

/// From now on glass in `window` sees `below` where nothing is drawn. The window has to be presented
/// again for a new picture (`Window::present_again`), but nothing has to be laid out or painted. It is
/// seen for as long as the caller keeps it.
pub fn set_below(below: Option<&Rc<dyn Below>>, window: &Window) {
    let id = window.window_handle().window_id();
    BELOW.with_borrow_mut(|own| match below {
        Some(below) => *own = Some((id, Rc::downgrade(below))),
        None if own.as_ref().is_some_and(|(other, _)| *other == id) => *own = None,
        None => {}
    });
}

/// Keeps what `paint` puts into `bounds` out of the window, for a layer with
/// [`layer::Contents::Capture`] that is painted later in the same frame. `bounds` has to lie in the
/// window. Glass in it can't see what the layer will lie on, and sees `ground` instead.
pub fn capture<R>(
    capture: &Rc<Capture>,
    bounds: Bounds<Pixels>,
    ground: Color,
    window: &mut Window,
    paint: impl FnOnce(&mut Window) -> R,
) -> R {
    take(capture, bounds, Take::Clear, window, |window| {
        let before = GROUND.replace(Some(ground));
        let result = paint(window);
        GROUND.set(before);
        result
    })
}

/// The same with what the window shows below it, so that the picture hides what is behind it.
pub fn capture_over<R>(
    capture: &Rc<Capture>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    paint: impl FnOnce(&mut Window) -> R,
) -> R {
    take(capture, bounds, Take::Keep, window, paint)
}

fn take<R>(
    capture: &Rc<Capture>,
    bounds: Bounds<Pixels>,
    begin: Take,
    window: &mut Window,
    paint: impl FnOnce(&mut Window) -> R,
) -> R {
    let area = Area::around(to_pixels(bounds, window.scale_factor()));
    capture.size.set([area.width(), area.height()]);
    let pass = |take| Rc::new(CapturePass { capture: capture.clone(), area, take });
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        window.paint_unclipped_render_pass(bounds, pass(begin));
        let result = paint(window);
        window.paint_unclipped_render_pass(bounds, pass(Take::End));
        result
    })
}

/// How a picture begins, or that it ends.
#[derive(Clone, Copy, PartialEq)]
enum Take {
    Clear,
    Keep,
    End,
}

/// Keeps what is in an area of the window, or takes what was drawn there since and puts back what
/// was there.
struct CapturePass {
    capture: Rc<Capture>,
    area: Area,
    take: Take,
}

impl gpui::RenderPass for CapturePass {
    fn draw(&self, context: &mut dyn Any) -> anyhow::Result<()> {
        #[cfg(target_os = "windows")]
        if let Some(context) = context.downcast_ref::<gpui_renderer_d3d11::D3D11RenderPassContext>() {
            return d3d11::run_capture(context, &self.capture, self.area, self.take);
        }
        #[cfg(any(not(target_os = "windows"), feature = "wgpu"))]
        if let Some(context) = context.downcast_mut::<gpui_renderer_wgpu::WgpuRenderPassContext>() {
            return wgpu::run_capture(context, &self.capture, self.area, self.take);
        }
        let _ = context;
        Ok(())
    }
}

struct LayerPass {
    frame: Frame,
    visible: Area,
}

impl gpui::RenderPass for LayerPass {
    fn draw(&self, context: &mut dyn Any) -> anyhow::Result<()> {
        self.draw_with(&[], context).map(|_| ())
    }

    fn draw_with(&self, next: &[&dyn gpui::RenderPass], context: &mut dyn Any) -> anyhow::Result<usize> {
        let next = next.iter().map_while(|pass| (*pass as &dyn Any).downcast_ref::<Self>());
        let passes: Vec<_> = std::iter::once(self).chain(next).map(|pass| (&pass.frame, pass.visible)).collect();
        #[cfg(target_os = "windows")]
        if let Some(context) = context.downcast_ref::<gpui_renderer_d3d11::D3D11RenderPassContext>() {
            d3d11::run(context, &passes)?;
            return Ok(passes.len() - 1);
        }
        #[cfg(any(not(target_os = "windows"), feature = "wgpu"))]
        if let Some(context) = context.downcast_mut::<gpui_renderer_wgpu::WgpuRenderPassContext>() {
            wgpu::run(context, &passes)?;
            return Ok(passes.len() - 1);
        }
        let _ = (context, passes);
        Ok(0)
    }
}
