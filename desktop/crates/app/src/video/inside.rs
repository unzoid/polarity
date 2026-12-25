//! Where no other program can draw into a window of the app, the app draws mpv's frames itself, before all else.
//! Glass sees them there like everything else it lies on.

use futures::StreamExt as _;
use futures::channel::mpsc::unbounded;
use gpui::{App, IntoElement, RenderPass, Styled as _, Task, Window, canvas};
use gpui_renderer_wgpu::{WgpuRenderPassContext, wgpu};
use polarity_backend::player::{INSIDE, Player as Mpv};
use polarity_film::inside::{Frame, Picture};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The film in the window.
pub struct Video {
    /// No two have the same.
    number: u64,
    film: Rc<RefCell<Option<Picture>>>,
    size: Cell<[u32; 2]>,
    following: RefCell<Option<Task<()>>>,
}

impl Video {
    pub fn new(_: &Window) -> anyhow::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Ok(Self {
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            film: Rc::default(),
            size: Cell::default(),
            following: RefCell::default(),
        })
    }

    /// What mpv is told to draw into.
    pub fn id(&self) -> isize {
        INSIDE
    }

    /// Draws what `mpv` plays from now on.
    pub fn begin(&self, mpv: &Mpv, window: &Window, cx: &App) {
        let Some(core) = mpv.core() else { return };
        let (told, mut frames) = unbounded();
        match Picture::new(core, move || told.unbounded_send(()).unwrap_or_default()) {
            Ok(film) => {
                film.resize(self.size.get());
                self.film.replace(Some(film));
            }
            Err(error) => return tracing::error!("no picture: {error:#}"),
        }
        self.following.replace(Some(window.spawn(cx, async move |cx| {
            while frames.next().await.is_some() {
                // One picture is enough for all that came since.
                while frames.try_recv().is_ok() {}
                if cx.update(|window, _| window.present_again()).is_err() {
                    return;
                }
            }
        })));
    }

    /// The film as the lowest part of the window.
    pub fn backdrop(&self) -> Option<impl IntoElement + use<>> {
        let pass = Pass { number: self.number, film: self.film.clone() };
        let paint = move |bounds, (), window: &mut Window, _: &mut App| window.paint_render_pass(bounds, Rc::new(pass));
        Some(canvas(|_, _, _| {}, paint).absolute().inset_0())
    }

    /// Makes it as large as the window it is in.
    pub fn fill(&self, inside: &Window) {
        let (extent, scale) = (inside.viewport_size(), inside.scale_factor());
        let size = [extent.width, extent.height].map(|side| (f32::from(side) * scale).round() as u32);
        if self.size.replace(size) != size
            && let Some(film) = &*self.film.borrow()
        {
            film.resize(size);
        }
    }
}

struct Pass {
    number: u64,
    film: Rc<RefCell<Option<Picture>>>,
}

/// The frame on the graphics card.
struct Shown {
    /// Of which film.
    number: u64,
    blitter: wgpu::util::TextureBlitter,
    format: wgpu::TextureFormat,
    texture: Option<wgpu::Texture>,
}

impl Shown {
    fn new(context: &WgpuRenderPassContext) -> Self {
        let blitter = wgpu::util::TextureBlitter::new(&context.device, context.format);
        Self { number: 0, blitter, format: context.format, texture: None }
    }

    fn take(&mut self, frame: &Frame, context: &WgpuRenderPassContext) {
        let [width, height] = frame.size;
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let texture = match self.texture.take_if(|texture| texture.size() == size) {
            Some(texture) => texture,
            None => context.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("film"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Bgra8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            }),
        };
        let rows = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * width), rows_per_image: None };
        context.queue.write_texture(texture.as_image_copy(), &frame.pixels, rows, size);
        self.texture = Some(texture);
    }
}

impl RenderPass for Pass {
    fn draw(&self, context: &mut dyn Any) -> anyhow::Result<()> {
        let Some(context) = context.downcast_mut::<WgpuRenderPassContext>() else { return Ok(()) };
        context.with_resources(
            |context| Ok(Shown::new(context)),
            |shown: &mut Shown, context| {
                if shown.format != context.format {
                    *shown = Shown::new(context);
                }
                // A film doesn't begin with the last frame of the one before.
                if std::mem::replace(&mut shown.number, self.number) != self.number {
                    shown.texture = None;
                }
                if let Some(film) = &*self.film.borrow() {
                    film.take(|frame| shown.take(frame, context));
                }
                if let Some(texture) = &shown.texture {
                    let texture = texture.create_view(&wgpu::TextureViewDescriptor::default());
                    shown.blitter.copy(&context.device, &mut context.encoder, &texture, &context.render_target_view);
                } else {
                    let color = wgpu::RenderPassColorAttachment {
                        view: &context.render_target_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    };
                    let black = wgpu::RenderPassDescriptor { color_attachments: &[Some(color)], ..Default::default() };
                    drop(context.encoder.begin_render_pass(&black));
                }
                Ok(())
            },
        )
    }
}

/// The glass needs no help here.
pub struct Sight;

impl Sight {
    pub fn new(_: &Window, _: &App) -> anyhow::Result<Self> {
        Ok(Self)
    }

    pub fn plugin(&self) -> Option<(PathBuf, String)> {
        None
    }

    pub fn end(self, _: &Window) {}
}

/// Whether nothing of the window is seen. The system stops drawing then, and says nothing about it.
pub fn is_minimized(_: &Window) -> bool {
    false
}

/// Hides the mouse pointer until the mouse moves.
pub fn hide_pointer(cx: &App) {
    cx.hide_cursor_until_mouse_moves();
}
