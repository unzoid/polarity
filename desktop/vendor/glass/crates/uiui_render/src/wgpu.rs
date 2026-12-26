//! Runs the commands of a [`Frame`] with wgpu, on systems without Direct3D. It does what `d3d11.rs` does.

use crate::Take;
use crate::frame::{
    Area, Blend, Command, Format, Frame, Quad, ShapeInstance, Slot, Surface, SurfaceId, Texture, WINDOW,
};
use crate::layer::{Capture, CompositingMode, ImageData};
use crate::order::{Kind, Step, TurnList};
use anyhow::{Context as _, Result};
use gpui_renderer_wgpu::{WgpuRenderPassContext as Window, wgpu};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak as SyncWeak};
use std::time::Duration;
use uiui_shaders::{self as shaders, Binding, Program, Stage};

const SLOT: u64 = size_of::<Slot>() as u64;
const KEPT_FRAMES: u32 = 240;
#[cfg(target_os = "macos")]
const MAX_POOL_BYTES: usize = 48 * 1024 * 1024;
#[cfg(not(target_os = "macos"))]
const MAX_POOL_BYTES: usize = 64 * 1024 * 1024;
/// Long enough that opening one thing after another doesn't make every surface anew.
const IDLE_TRIM_DELAY: Duration = Duration::from_secs(10);

type SharedImageMap = HashMap<u64, (Arc<AtomicBool>, wgpu::TextureView)>;

/// Shares uploaded image textures across all `Backend` instances that use the same `wgpu::Device`.
/// This allows releasing CPU pixels on macOS after first upload without breaking secondary windows
/// that reference the same `Rc<ImageData>` (e.g. cached symbols, avatars, or press highlights).
fn shared_images_for(device: &Arc<wgpu::Device>) -> Arc<Mutex<SharedImageMap>> {
    static DEVICE_IMAGES: OnceLock<Mutex<HashMap<usize, SyncWeak<Mutex<SharedImageMap>>>>> = OnceLock::new();
    let registry = DEVICE_IMAGES.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = registry.lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, weak| weak.strong_count() > 0);
    let key = Arc::as_ptr(device) as usize;
    if let Some(existing) = map.get(&key).and_then(SyncWeak::upgrade) {
        return existing;
    }
    let created = Arc::new(Mutex::new(HashMap::new()));
    map.insert(key, Arc::downgrade(&created));
    created
}

fn surface_bytes(format: Format, size: [u32; 2], levels: u32) -> usize {
    let bpp: usize = match format {
        Format::Color | Format::Chain => 4,
        Format::Field => 8,
    };
    let mut total = 0usize;
    for level in 0..levels.max(1) {
        let w = (size[0] >> level).max(1) as usize;
        let h = (size[1] >> level).max(1) as usize;
        total += w * h * bpp;
    }
    total
}

/// Draws frames into the window, the first at the bottom. Pixels outside of the area that comes with a
/// frame keep what they show.
pub(crate) fn run(window: &mut Window, frames: &[(&Frame, Area)]) -> Result<()> {
    window
        .with_resources(|window| Ok(Backend::new(window)), |backend: &mut Backend, window| backend.run(window, frames))
}

/// Begins or ends what [`crate::capture`] does.
pub(crate) fn run_capture(window: &mut Window, capture: &Rc<Capture>, area: Area, take: Take) -> Result<()> {
    let held = area.intersection(whole(window));
    if held.is_empty() {
        return Ok(());
    }
    window.with_resources(
        |window| Ok(Backend::new(window)),
        |backend: &mut Backend, window| {
            backend.idle_trim.touch();
            let cache_arc = Arc::clone(&backend.cache);
            let mut cache = cache_arc.lock().unwrap_or_else(|e| e.into_inner());
            cache.captures.retain(|captured| captured.alive.load(Ordering::Acquire));
            let captured = backend.captured(&mut cache, capture, [area.width(), area.height()]);
            let within = wgpu::Origin3d { x: (held.left - area.left) as u32, y: (held.top - area.top) as u32, z: 0 };
            let place = wgpu::Origin3d { x: held.left as u32, y: held.top as u32, z: 0 };
            let size = extent([held.width(), held.height()]);
            let taken = if take == Take::End { &captured.picture } else { &captured.behind };
            let encoder = &mut window.encoder;
            encoder.copy_texture_to_texture(at(&window.render_target, place), at(taken, within), size);
            match take {
                Take::End => encoder.copy_texture_to_texture(
                    at(&captured.behind, within),
                    at(&window.render_target, place),
                    size,
                ),
                Take::Clear => backend.erase(window, held),
                Take::Keep => {}
            }
            drop(cache);
            backend.idle_trim.schedule(&backend.device, &backend.cache, &backend.images);
            Ok(())
        },
    )
}

fn whole(window: &Window) -> Area {
    Area { left: 0, top: 0, right: window.size.width.0, bottom: window.size.height.0 }
}

fn extent([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d { width, height, depth_or_array_layers: 1 }
}

fn at(texture: &wgpu::Texture, origin: wgpu::Origin3d) -> wgpu::TexelCopyTextureInfo<'_> {
    wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin, aspect: wgpu::TextureAspect::All }
}

/// The surfaces of a [`Capture`].
struct Captured {
    id: u64,
    alive: Arc<AtomicBool>,
    picture: wgpu::Texture,
    picture_view: wgpu::TextureView,
    /// What the window showed before.
    behind: wgpu::Texture,
    size: [u32; 2],
}

/// GPU caches owned by [`Backend`] that can also be trimmed from the idle-reclaim thread
/// when rendering stops (0 FPS idle).
#[derive(Default)]
struct GpuCache {
    /// One set for everything that is drawn before the frame is sent off.
    tables: Vec<Tables>,
    surfaces: Vec<Pooled>,
    captures: Vec<Captured>,
}

impl GpuCache {
    /// Lets go of what has not been needed for a while, and caps idle pooled memory.
    fn tidy(&mut self, images: &Mutex<SharedImageMap>) {
        for surface in &mut self.surfaces {
            surface.idle += 1;
        }
        self.surfaces.retain(|surface| surface.idle <= KEPT_FRAMES);
        self.cap_pool_bytes();
        for tables in &mut self.tables {
            tables.idle += 1;
        }
        while self.tables.last().is_some_and(|tables| tables.idle > KEPT_FRAMES) {
            self.tables.pop();
        }
        self.captures.retain(|captured| captured.alive.load(Ordering::Acquire));
        let mut images = images.lock().unwrap_or_else(|e| e.into_inner());
        images.retain(|_, (alive, _)| alive.load(Ordering::Acquire));
    }

    fn cap_pool_bytes(&mut self) {
        let mut total_bytes: usize = self.surfaces.iter().map(|surface| surface.bytes).sum();
        while total_bytes > MAX_POOL_BYTES {
            let Some((index, _)) = self
                .surfaces
                .iter()
                .enumerate()
                .filter(|(_, surface)| !surface.used && surface.idle > 1)
                .max_by_key(|(_, surface)| (surface.idle, surface.bytes))
            else {
                break;
            };
            total_bytes -= self.surfaces.swap_remove(index).bytes;
        }
    }
}

#[derive(Default)]
struct IdleTrimInner {
    generation: u64,
    running: bool,
    stopped: bool,
}

/// Debounced idle trimmer that releases unused pooled surfaces, completed captures,
/// dead image textures, and frame tables after rendering goes idle (0 FPS).
struct IdleTrimState {
    inner: Mutex<IdleTrimInner>,
    wake: Condvar,
}

impl IdleTrimState {
    fn new() -> Arc<Self> {
        Arc::new(Self { inner: Mutex::new(IdleTrimInner::default()), wake: Condvar::new() })
    }

    /// Marks activity at the start of a render pass so any waking idle trimmer defers.
    fn touch(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !inner.stopped {
            inner.generation = inner.generation.wrapping_add(1);
        }
    }

    fn schedule(
        self: &Arc<Self>,
        device: &Arc<wgpu::Device>,
        cache: &Arc<Mutex<GpuCache>>,
        images: &Arc<Mutex<SharedImageMap>>,
    ) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.stopped {
            return;
        }
        inner.generation = inner.generation.wrapping_add(1);
        if inner.running {
            return;
        }
        inner.running = true;
        drop(inner);

        let state = Arc::clone(self);
        let device = Arc::clone(device);
        let cache = Arc::clone(cache);
        let images = Arc::clone(images);
        let spawned = std::thread::Builder::new()
            .name("uiui-idle-trim".into())
            .spawn(move || state.run_loop(device, cache, images));
        if spawned.is_err() {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.running = false;
        }
    }

    fn stop(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.stopped = true;
        self.wake.notify_all();
    }

    fn run_loop(&self, device: Arc<wgpu::Device>, cache: Arc<Mutex<GpuCache>>, images: Arc<Mutex<SharedImageMap>>) {
        loop {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.stopped {
                inner.running = false;
                return;
            }
            let target_gen = inner.generation;
            let (guard, _) = self
                .wake
                .wait_timeout_while(inner, IDLE_TRIM_DELAY, |inner| !inner.stopped)
                .unwrap_or_else(|e| e.into_inner());
            inner = guard;
            if inner.stopped {
                inner.running = false;
                return;
            }
            if inner.generation != target_gen {
                continue;
            }
            drop(inner);

            let mut dropped = false;
            let still_idle = {
                let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
                let idle = {
                    let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    !inner.stopped && inner.generation == target_gen
                };
                if idle {
                    let surfaces_before = cache.surfaces.len();
                    cache.surfaces.retain(|surface| surface.used);
                    if cache.surfaces.len() != surfaces_before {
                        dropped = true;
                    }
                    let captures_before = cache.captures.len();
                    cache.captures.retain(|captured| captured.alive.load(Ordering::Acquire));
                    if cache.captures.len() != captures_before {
                        dropped = true;
                    }
                    if !cache.tables.is_empty() {
                        cache.tables.clear();
                        dropped = true;
                    }
                }
                idle
            };
            {
                let mut images = images.lock().unwrap_or_else(|e| e.into_inner());
                let images_before = images.len();
                images.retain(|_, (alive, _)| alive.load(Ordering::Acquire));
                if images.len() != images_before {
                    dropped = true;
                }
            }

            if dropped {
                let mut backoff = Duration::from_millis(25);
                for attempt in 0..4 {
                    if let Ok(wgpu::PollStatus::QueueEmpty) = device.poll(wgpu::PollType::Poll) {
                        break;
                    }
                    if attempt == 3 {
                        break;
                    }
                    let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    let (guard, _) = self
                        .wake
                        .wait_timeout_while(inner, backoff, |inner| !inner.stopped)
                        .unwrap_or_else(|e| e.into_inner());
                    if guard.stopped || guard.generation != target_gen {
                        break;
                    }
                    backoff = (backoff * 2).min(Duration::from_millis(200));
                }
            }

            if still_idle {
                let idle_after_poll = {
                    let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    !inner.stopped && inner.generation == target_gen
                };
                if idle_after_poll {
                    gpui_renderer_wgpu::run_idle_reclaim_hook();
                }
            }

            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.stopped || inner.generation == target_gen {
                inner.running = false;
                return;
            }
        }
    }
}

/// How a program is told what it reads.
struct Layout {
    bindings: &'static [(u32, Binding)],
    group: wgpu::BindGroupLayout,
}

/// A way to draw, by the names of its shaders, its blending and the format of its target.
type Look = (&'static str, &'static str, Blend, wgpu::TextureFormat);

/// Pipelines and modules compiled on demand or warmed on a background thread.
struct Shared {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    /// By their number and whether they are for vertices, whose resources have a group of their own.
    modules: Mutex<HashMap<(usize, bool), wgpu::ShaderModule>>,
    layouts: Mutex<HashMap<&'static str, wgpu::BindGroupLayout>>,
    looks: Mutex<HashMap<Look, wgpu::RenderPipeline>>,
    kernels: Mutex<HashMap<&'static str, wgpu::ComputePipeline>>,
    eraser: Mutex<HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>>,
    cancel: AtomicBool,
}

struct Backend {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    /// That of the window.
    format: wgpu::TextureFormat,
    /// OpenGL shares mip bounds across all views of a texture, so chains can't read and write the same one.
    is_gl: bool,
    shared: Arc<Shared>,
    layouts: HashMap<&'static str, Layout>,
    looks: HashMap<Look, wgpu::RenderPipeline>,
    kernels: HashMap<&'static str, wgpu::ComputePipeline>,
    eraser: Option<wgpu::RenderPipeline>,
    chain_blitter: Option<wgpu::util::TextureBlitter>,
    sampler: wgpu::Sampler,
    /// Stands where a shape or a layer has no texture.
    nothing: wgpu::TextureView,
    next_tables: usize,
    frame: u64,
    cache: Arc<Mutex<GpuCache>>,
    images: Arc<Mutex<SharedImageMap>>,
    idle_trim: Arc<IdleTrimState>,
    turns: TurnList,
    surface_offsets: Vec<usize>,
    last_turn: Vec<usize>,
    places: Vec<Option<usize>>,
}

/// One upload per group of layers, with a separate binding range for each layer.
struct Tables {
    data: wgpu::Buffer,
    frames: Vec<Offsets>,
    idle: u32,
}

#[derive(Clone, Copy)]
struct Offsets {
    slots: usize,
    clips: usize,
    elements: usize,
    shapes: usize,
    end: usize,
}

#[derive(Clone, Copy)]
struct Table<'a> {
    data: &'a wgpu::Buffer,
    offsets: Offsets,
}

struct Pooled {
    format: Format,
    size: [u32; 2],
    levels: u32,
    bytes: usize,
    texture: wgpu::Texture,
    all: wgpu::TextureView,
    /// One for every level.
    level_views: Vec<wgpu::TextureView>,
    used: bool,
    /// Frames since it was last needed.
    idle: u32,
}

/// The window or a surface, with what is drawn into it.
struct Open {
    target: (usize, SurfaceId),
    format: wgpu::TextureFormat,
    look: Option<Look>,
    clip: Area,
    pass: wgpu::RenderPass<'static>,
}

fn bytes<T: Copy>(values: &[T]) -> &[u8] {
    // SAFETY: only called with `repr(C)` structs of 32-bit numbers, which have no padding.
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), std::mem::size_of_val(values)) }
}

fn buffer(device: &wgpu::Device, needed: usize, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("uiui"),
        size: needed.max(4096).next_power_of_two() as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl Offsets {
    fn new(frame: &Frame, slots: usize) -> Self {
        // Slots already obey the device's storage alignment. Empty arrays still need a binding.
        let reserve = |bytes: usize| bytes.max(1).next_multiple_of(SLOT as usize);
        let clips = slots + reserve(std::mem::size_of_val(frame.slots.as_slice()));
        let elements = clips + reserve(std::mem::size_of_val(frame.clips.as_slice()));
        let shapes = elements + reserve(std::mem::size_of_val(frame.elements.as_slice()));
        let end = shapes + reserve(std::mem::size_of_val(frame.shapes.as_slice()));
        Self { slots, clips, elements, shapes, end }
    }
}

impl Tables {
    fn new(device: &wgpu::Device) -> Self {
        let data = buffer(device, 0, wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX);
        Self { data, frames: Vec::new(), idle: 0 }
    }

    fn fill(&mut self, window: &Window, frames: &[(&Frame, Area)]) -> Result<()> {
        self.frames.clear();
        let mut size = 0;
        for (frame, _) in frames {
            let offsets = Offsets::new(frame, size);
            size = offsets.end;
            self.frames.push(offsets);
        }
        if self.data.size() < size as u64 {
            self.data = buffer(&window.device, size, self.data.usage());
        }
        let size = wgpu::BufferSize::new(size as u64).context("no layer data")?;
        let mut write =
            window.queue.write_buffer_with(&self.data, 0, size).context("could not upload the layer data")?;
        let target = [0.0, 0.0, window.size.width.0 as f32, window.size.height.0 as f32];
        for ((frame, _), offsets) in frames.iter().zip(&self.frames) {
            let mut put = |at: usize, data: &[u8]| {
                if !data.is_empty() {
                    write.slice(at..at + data.len()).copy_from_slice(data);
                }
            };
            put(offsets.slots, bytes(&frame.slots));
            put(offsets.clips, bytes(&frame.clips));
            put(offsets.elements, bytes(&frame.elements));
            put(offsets.shapes, bytes(&frame.shapes));
            put(offsets.slots + frame.surfaces[WINDOW].target as usize * SLOT as usize, bytes(&target));
        }
        self.idle = 0;
        Ok(())
    }

    fn table(&self, frame: usize) -> Table<'_> {
        Table { data: &self.data, offsets: self.frames[frame] }
    }
}

impl<'a> Table<'a> {
    fn binding(&self, start: usize, end: usize) -> wgpu::BindingResource<'a> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: self.data,
            offset: start as u64,
            size: wgpu::BufferSize::new((end - start) as u64),
        })
    }

    fn slot(&self, slot: u32) -> wgpu::BindingResource<'a> {
        let start = self.offsets.slots + slot as usize * SLOT as usize;
        self.binding(start, start + SLOT as usize)
    }
}

fn blend_state(blend: Blend) -> Option<wgpu::BlendState> {
    use wgpu::BlendFactor::{One, OneMinusDstAlpha, OneMinusSrcAlpha, SrcAlpha, Zero};
    let (src_factor, dst_factor) = match blend {
        Blend::Replace => return None,
        Blend::Under => (OneMinusDstAlpha, One),
        Blend::Mode(CompositingMode::SourceOver) => (One, OneMinusSrcAlpha),
        Blend::Mode(CompositingMode::DestinationOut) => (Zero, OneMinusSrcAlpha),
        Blend::Mode(CompositingMode::DestinationIn) => (Zero, SrcAlpha),
    };
    let both = wgpu::BlendComponent { src_factor, dst_factor, operation: wgpu::BlendOperation::Add };
    Some(wgpu::BlendState { color: both, alpha: both })
}

fn texture(
    device: &wgpu::Device,
    size: [u32; 2],
    levels: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("uiui"),
        size: extent(size),
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// Resources of vertex programs are in the second group, because their numbers mean something else.
fn group_of(program: &Program) -> u32 {
    u32::from(program.stage == Stage::Vertex)
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.shared.cancel.store(true, Ordering::Relaxed);
        self.idle_trim.stop();
    }
}

#[cfg(target_os = "macos")]
thread_local! {
    static PREPARED: std::cell::RefCell<Option<std::sync::mpsc::Receiver<Arc<Shared>>>> =
        const { std::cell::RefCell::new(None) };
}

/// Compile the common first-window effects in parallel with application launch.
#[cfg(target_os = "macos")]
pub fn prepare_first_window() {
    let (send, receive) = std::sync::mpsc::channel();
    PREPARED.set(Some(receive));
    gpui_renderer_wgpu::WgpuContext::prepare_first_window(move |context, format| {
        let shared = Arc::new(Shared::new(context.device.clone(), context.queue.clone()));
        if send.send(shared.clone()).is_ok() {
            shared.warm_first_frame(format);
        }
    });
}

impl Backend {
    fn new(window: &Window) -> Self {
        let device = window.device.clone();
        let queue = window.queue.clone();
        let is_gl = window.backend == wgpu::Backend::Gl;
        #[cfg(target_os = "macos")]
        let prepared = PREPARED.take().and_then(|job| job.try_recv().ok()).filter(|s| Arc::ptr_eq(&s.device, &device));
        #[cfg(not(target_os = "macos"))]
        let prepared: Option<Arc<Shared>> = None;
        let shared = prepared.unwrap_or_else(|| Arc::new(Shared::new(device.clone(), queue.clone())));
        shared.spawn_warmup(window.format, is_gl);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("uiui"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let nothing =
            texture(&device, [1, 1], 1, wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureUsages::TEXTURE_BINDING);
        let images = shared_images_for(&device);
        Self {
            queue,
            format: window.format,
            is_gl,
            shared,
            layouts: HashMap::new(),
            looks: HashMap::new(),
            kernels: HashMap::new(),
            eraser: None,
            chain_blitter: None,
            sampler,
            nothing: view(&nothing),
            next_tables: 0,
            frame: 0,
            cache: Arc::new(Mutex::new(GpuCache::default())),
            images,
            idle_trim: IdleTrimState::new(),
            turns: TurnList::default(),
            surface_offsets: Vec::new(),
            last_turn: Vec::new(),
            places: Vec::new(),
            device,
        }
    }

    fn pixels(&self, format: Format) -> wgpu::TextureFormat {
        match format {
            Format::Color => self.format,
            Format::Chain => wgpu::TextureFormat::Rgba8Unorm,
            Format::Field => wgpu::TextureFormat::Rgba16Float,
        }
    }

    fn run(&mut self, window: &mut Window, frames: &[(&Frame, Area)]) -> Result<()> {
        self.idle_trim.touch();
        let cache_arc = Arc::clone(&self.cache);
        let mut cache = cache_arc.lock().unwrap_or_else(|e| e.into_inner());
        if self.format != window.format {
            self.format = window.format;
            cache.surfaces.clear();
            cache.captures.clear();
            self.eraser = None;
            self.shared.cancel.store(true, Ordering::Relaxed);
            self.shared = Arc::new(Shared::new(self.device.clone(), self.queue.clone()));
            self.shared.spawn_warmup(self.format, self.is_gl);
        }
        if self.frame != window.frame {
            self.frame = window.frame;
            self.next_tables = 0;
            cache.tidy(&self.images);
        }
        // What is written to a buffer is there before the whole frame, so each one is used once.
        let batch = self.next_tables;
        self.next_tables += 1;
        while cache.tables.len() < self.next_tables {
            cache.tables.push(Tables::new(&self.device));
        }
        cache.tables[batch].fill(window, frames)?;

        self.surface_offsets.clear();
        let mut count = 0;
        for (frame, _) in frames {
            self.surface_offsets.push(count);
            count += frame.surfaces.len();
        }
        self.last_turn.clear();
        self.last_turn.resize(count, 0);
        self.places.clear();
        self.places.resize(count, None);

        let of = |step: &Step| &frames[step.frame].0.commands[step.command];
        let mut turns = std::mem::take(&mut self.turns);
        turns.build(frames.len(), |index| frames[index].0);
        for (index, (_, range)) in turns.ranges.iter().enumerate() {
            for step in &turns.steps[range.clone()] {
                let base = self.surface_offsets[step.frame];
                of(step).each_surface(|surface| self.last_turn[base + surface] = index);
            }
        }
        let mut pass = Pass { window, frames, batch, open: None };
        let result = (|| -> Result<()> {
            for (index, (kind, range)) in turns.ranges.iter().enumerate() {
                let steps = &turns.steps[range.clone()];
                let mut needed = Vec::new();
                for step in steps {
                    of(step).each_surface(|surface| needed.push((step.frame, surface)));
                }
                for &(frame, surface) in &needed {
                    let slot = self.surface_offsets[frame] + surface;
                    if self.places[slot].is_none() {
                        self.places[slot] = Some(self.take(&mut cache, &frames[frame].0.surfaces[surface]));
                    }
                }
                if *kind == Kind::Blur {
                    self.chains(&mut cache, &mut pass, steps)?;
                } else {
                    for step in steps {
                        self.command(&mut cache, &mut pass, step.frame, of(step))?;
                    }
                }
                for (frame, surface) in needed {
                    let slot = self.surface_offsets[frame] + surface;
                    if self.last_turn[slot] == index
                        && let Some(place) = self.places[slot]
                    {
                        cache.surfaces[place].used = false;
                    }
                }
            }
            Ok(())
        })();
        self.turns = turns;
        cache.surfaces.iter_mut().for_each(|surface| surface.used = false);
        cache.cap_pool_bytes();
        drop(cache);
        self.idle_trim.schedule(&self.device, &self.cache, &self.images);
        result
    }

    /// Finds a free surface or makes one.
    fn take(&self, cache: &mut GpuCache, wanted: &Surface) -> usize {
        self.take_surface(cache, wanted.format, wanted.size, wanted.levels)
    }

    fn take_surface(&self, cache: &mut GpuCache, format: Format, size: [u32; 2], levels: u32) -> usize {
        let is_same =
            |pooled: &Pooled| !pooled.used && pooled.format == format && pooled.size == size && pooled.levels == levels;
        let index = cache.surfaces.iter().position(is_same).unwrap_or_else(|| {
            let usage = match format {
                Format::Chain if self.is_gl && levels > 1 => wgpu::TextureUsages::RENDER_ATTACHMENT,
                Format::Chain => wgpu::TextureUsages::STORAGE_BINDING,
                _ => wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
            };
            let usage = usage | wgpu::TextureUsages::TEXTURE_BINDING;
            let texture = texture(&self.device, size, levels, self.pixels(format), usage);
            let level_views = (0..levels).map(|level| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            });
            cache.surfaces.push(Pooled {
                format,
                size,
                levels,
                bytes: surface_bytes(format, size, levels),
                level_views: level_views.collect(),
                all: view(&texture),
                texture,
                used: false,
                idle: 0,
            });
            cache.surfaces.len() - 1
        });
        cache.surfaces[index].used = true;
        cache.surfaces[index].idle = 0;
        index
    }

    fn pooled<'a>(&self, cache: &'a GpuCache, frame: usize, surface: SurfaceId) -> Result<&'a Pooled> {
        let place = self.places[self.surface_offsets[frame] + surface].context("the window can't be read directly")?;
        Ok(&cache.surfaces[place])
    }

    fn command(&mut self, cache: &mut GpuCache, pass: &mut Pass, frame: usize, command: &Command) -> Result<()> {
        match command {
            Command::Clear(surface) => self.open(cache, pass, frame, *surface, true)?,
            Command::Copy { from, to } => {
                pass.open = None;
                let held = from.intersection(whole(pass.window));
                if held != *from {
                    // The window became smaller after the frame was made.
                    self.open(cache, pass, frame, *to, true)?;
                    pass.open = None;
                }
                if !held.is_empty() {
                    let place = wgpu::Origin3d { x: held.left as u32, y: held.top as u32, z: 0 };
                    let within =
                        wgpu::Origin3d { x: (held.left - from.left) as u32, y: (held.top - from.top) as u32, z: 0 };
                    let to = &self.pooled(cache, frame, *to)?.texture;
                    let size = extent([held.width(), held.height()]);
                    pass.window.encoder.copy_texture_to_texture(
                        at(&pass.window.render_target, place),
                        at(to, within),
                        size,
                    );
                }
            }
            // Only another program's window can be below this one, and only on Windows.
            Command::Below { .. } => {}
            Command::Shapes { target, first, count, texture, blend, is_inside, .. } => {
                let shown = match texture {
                    Texture::None => None,
                    Texture::Atlas(id) => pass.window.atlas_texture(*id),
                    Texture::Image(image) => Some(self.image(image)?),
                    Texture::Capture(capture) => {
                        Some(self.captured(cache, capture, capture.size.get()).picture_view.clone())
                    }
                };
                let shown = shown.unwrap_or_else(|| self.nothing.clone());
                let program = if *is_inside { &shaders::SHAPE_INSIDE_PS } else { &shaders::SHAPE_PS };
                self.open(cache, pass, frame, *target, false)?;
                self.look(pass, &shaders::SHAPE_VS, program, *blend)?;
                let bound = pass.frames[frame].0.surfaces[*target].target;
                let tables = cache.tables[pass.batch].table(frame);
                let vertex = self.group(&shaders::SHAPE_VS, tables, bound, |_| None, |_| None)?;
                let pixel = self.group(program, tables, bound, |_| Some(&shown), |_| None)?;
                let open = pass.open.as_mut().context("nothing is drawn into")?;
                open.pass.set_bind_group(0, &pixel, &[]);
                open.pass.set_bind_group(1, &vertex, &[]);
                open.pass
                    .set_vertex_buffer(0, tables.data.slice(tables.offsets.shapes as u64..tables.offsets.end as u64));
                open.pass.draw(0..4, *first..first + count);
            }
            Command::Quad(quad) => self.quad(cache, pass, frame, quad)?,
            Command::Dust { target, picture, place, count, blend, .. } => {
                let shown = self.captured(cache, picture, picture.size.get()).picture_view.clone();
                self.open(cache, pass, frame, *target, false)?;
                self.look(pass, &shaders::DUST_VS, &shaders::DUST_PS, *blend)?;
                let bound = pass.frames[frame].0.surfaces[*target].target;
                let tables = cache.tables[pass.batch].table(frame);
                let vertex = self.group(&shaders::DUST_VS, tables, bound, |_| None, |_| Some(*place))?;
                let pixel = self.group(&shaders::DUST_PS, tables, bound, |_| Some(&shown), |_| Some(*place))?;
                let open = pass.open.as_mut().context("nothing is drawn into")?;
                open.pass.set_bind_group(0, &pixel, &[]);
                open.pass.set_bind_group(1, &vertex, &[]);
                open.pass.draw(0..4, 0..*count);
            }
            Command::Chain { .. } => anyhow::bail!("chains are filled together"),
        }
        Ok(())
    }

    fn quad(&mut self, cache: &GpuCache, pass: &mut Pass, frame: usize, quad: &Quad) -> Result<()> {
        self.open(cache, pass, frame, quad.target, false)?;
        self.look(pass, &shaders::SURFACE_VS, quad.program, quad.blend)?;
        let bound = pass.frames[frame].0.surfaces[quad.target].target;
        let tables = cache.tables[pass.batch].table(frame);
        let views =
            quad.textures.iter().map(|(number, surface)| Ok((*number, &self.pooled(cache, frame, *surface)?.all)));
        let views: Vec<_> = views.collect::<Result<_>>()?;
        let view = |number| views.iter().find(|(own, _)| *own == number).map(|(_, view)| *view);
        let slot = |number| quad.slots.iter().find(|(own, _)| *own == number).map(|(_, slot)| *slot);
        let pixel = self.group(quad.program, tables, bound, view, slot)?;
        let vertex = self.group(&shaders::SURFACE_VS, tables, bound, |_| None, |_| Some(quad.place))?;
        let open = pass.open.as_mut().context("nothing is drawn into")?;
        open.pass.set_bind_group(0, &pixel, &[]);
        open.pass.set_bind_group(1, &vertex, &[]);
        open.pass.draw(0..4, 0..1);
        Ok(())
    }

    /// Fills chains, every level of all of them at the same time.
    fn chains(&mut self, cache: &mut GpuCache, pass: &mut Pass, steps: &[Step]) -> Result<()> {
        pass.open = None;
        for program in [&shaders::CHAIN_MIRROR_CS, &shaders::CHAIN_DOWNSAMPLE_CS] {
            self.kernel(program);
        }
        // On OpenGL, binding one mip level of a texture as a sampled view sets TEXTURE_BASE_LEVEL
        // and TEXTURE_MAX_LEVEL on the whole GL texture object, causing imageStore to the next mip
        // level of that same texture to be rejected as out-of-range. Compute each level into its own
        // single-mip texture and blit them into the multi-mip chain afterwards.
        let mut scratches: Vec<(usize, SurfaceId, Vec<usize>)> = Vec::new();
        if self.is_gl {
            for (step_index, step) in steps.iter().enumerate() {
                let Command::Chain { output, size, levels, .. } = &pass.frames[step.frame].0.commands[step.command]
                else {
                    continue;
                };
                if levels.is_empty() {
                    continue;
                }
                let mut chain_scratch = Vec::with_capacity(1 + levels.len());
                chain_scratch.push(self.take_surface(cache, Format::Chain, *size, 1));
                for &(_, level_size) in levels {
                    chain_scratch.push(self.take_surface(cache, Format::Chain, level_size, 1));
                }
                scratches.push((step_index, *output, chain_scratch));
            }
        }
        {
            let mut compute = pass.window.encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            for level in 0.. {
                let program = if level == 0 { &shaders::CHAIN_MIRROR_CS } else { &shaders::CHAIN_DOWNSAMPLE_CS };
                compute.set_pipeline(&self.kernels[program.name]);
                let mut any = false;
                for (step_index, step) in steps.iter().enumerate() {
                    let Command::Chain { source, output, mirror, size, levels } =
                        &pass.frames[step.frame].0.commands[step.command]
                    else {
                        continue;
                    };
                    let scratch = scratches.iter().find(|(i, _, _)| *i == step_index).map(|(_, _, s)| s.as_slice());
                    let output = self.pooled(cache, step.frame, *output)?;
                    let (read, written, slot, size) = match level {
                        0 => {
                            let written = match scratch {
                                Some(s) => &cache.surfaces[s[0]].level_views[0],
                                None => &output.level_views[0],
                            };
                            (&self.pooled(cache, step.frame, *source)?.all, written, *mirror, *size)
                        }
                        _ => match levels.get(level - 1) {
                            Some((slot, size)) => match scratch {
                                Some(s) => (
                                    &cache.surfaces[s[level - 1]].all,
                                    &cache.surfaces[s[level]].level_views[0],
                                    *slot,
                                    *size,
                                ),
                                None => (&output.level_views[level - 1], &output.level_views[level], *slot, *size),
                            },
                            None => continue,
                        },
                    };
                    any = true;
                    let tables = cache.tables[pass.batch].table(step.frame);
                    let view = |number| Some(if number == 1 { written } else { read });
                    let group = self.group(program, tables, 0, view, |_| Some(slot))?;
                    compute.set_bind_group(0, &group, &[]);
                    compute.dispatch_workgroups(size[0].div_ceil(16), size[1].div_ceil(16), 1);
                }
                if !any {
                    break;
                }
            }
        }
        if !scratches.is_empty() {
            if self.chain_blitter.is_none() {
                self.chain_blitter =
                    Some(wgpu::util::TextureBlitter::new(&self.device, wgpu::TextureFormat::Rgba8Unorm));
            }
            let blitter = self.chain_blitter.as_ref().expect("chain blitter initialized");
            for (step_index, output, chain_scratch) in &scratches {
                let frame = steps[*step_index].frame;
                let place =
                    self.places[self.surface_offsets[frame] + *output].context("the window can't be read directly")?;
                let output = &cache.surfaces[place];
                for (level, &scratch_place) in chain_scratch.iter().enumerate() {
                    blitter.copy(
                        &self.device,
                        &mut pass.window.encoder,
                        &cache.surfaces[scratch_place].all,
                        &output.level_views[level],
                    );
                }
            }
            for (_, _, chain_scratch) in scratches {
                for scratch_place in chain_scratch {
                    cache.surfaces[scratch_place].used = false;
                }
            }
        }
        Ok(())
    }

    /// Begins to draw into the window or a surface of a frame.
    fn open(&self, cache: &GpuCache, pass: &mut Pass, frame: usize, target: SurfaceId, clears: bool) -> Result<()> {
        if !clears && let Some(open) = &mut pass.open {
            if open.target == (frame, target) {
                return Ok(());
            }
            // Successive layer trees share the same window attachment. Only their clips differ.
            if target == WINDOW && open.target.1 == WINDOW {
                let seen = pass.frames[frame].1.intersection(whole(pass.window));
                if !seen.is_empty() {
                    if open.clip != seen {
                        open.pass.set_scissor_rect(seen.left as u32, seen.top as u32, seen.width(), seen.height());
                        open.clip = seen;
                    }
                    open.target = (frame, target);
                    return Ok(());
                }
            }
        }
        // The one before has to end first.
        pass.open = None;
        let (view, format, size, seen) = if target == WINDOW {
            let all = whole(pass.window);
            (
                &pass.window.render_target_view,
                self.format,
                [all.width(), all.height()],
                pass.frames[frame].1.intersection(all),
            )
        } else {
            let pooled = self.pooled(cache, frame, target)?;
            let [width, height] = pooled.size;
            let all = Area { left: 0, top: 0, right: width as i32, bottom: height as i32 };
            (&pooled.level_views[0], self.pixels(pooled.format), pooled.size, all)
        };
        let load = if clears { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load };
        let mut own = begin(&mut pass.window.encoder, view, load);
        own.set_viewport(0.0, 0.0, size[0] as f32, size[1] as f32, 0.0, 1.0);
        let seen = if seen.is_empty() { Area { left: 0, top: 0, right: 0, bottom: 0 } } else { seen };
        own.set_scissor_rect(seen.left as u32, seen.top as u32, seen.width(), seen.height());
        pass.open = Some(Open { target: (frame, target), format, look: None, clip: seen, pass: own });
        Ok(())
    }

    fn ensure_layout(&mut self, program: &'static Program) {
        self.layouts
            .entry(program.name)
            .or_insert_with(|| Layout { bindings: program.wgsl.bindings, group: self.shared.layout(program) });
    }

    /// Everything a program reads. Its tables have the same numbers in all of them.
    fn group<'a>(
        &'a self,
        program: &'static Program,
        tables: Table<'a>,
        bound: u32,
        view: impl Fn(u32) -> Option<&'a wgpu::TextureView>,
        slot: impl Fn(u32) -> Option<u32>,
    ) -> Result<wgpu::BindGroup> {
        let layout = self.layouts.get(program.name).context("the layout was not made")?;
        let entries = layout.bindings.iter().map(|(binding, kind)| {
            let missing = || format!("{} has nothing at {binding}", program.name);
            let resource = match (kind, binding) {
                // A layer without a mask has no second texture, and its shader doesn't look at it.
                (Binding::Texture, _) => wgpu::BindingResource::TextureView(view(*binding).unwrap_or(&self.nothing)),
                (Binding::Written, _) => wgpu::BindingResource::TextureView(view(*binding).with_context(missing)?),
                (Binding::Sampler, _) => wgpu::BindingResource::Sampler(&self.sampler),
                (Binding::Buffer, 20) => tables.slot(bound),
                (Binding::Buffer, 21) => tables.binding(tables.offsets.clips, tables.offsets.elements),
                (Binding::Buffer, 22) => tables.binding(tables.offsets.elements, tables.offsets.shapes),
                (Binding::Buffer, _) => tables.slot(slot(*binding).with_context(missing)?),
            };
            Ok(wgpu::BindGroupEntry { binding: *binding, resource })
        });
        let entries: Vec<_> = entries.collect::<Result<_>>()?;
        let label = Some(program.name);
        Ok(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label,
            layout: &layout.group,
            entries: &entries,
        }))
    }

    /// Makes what is open draw with two programs.
    fn look(&mut self, pass: &mut Pass, vs: &'static Program, ps: &'static Program, blend: Blend) -> Result<()> {
        let open = pass.open.as_mut().context("nothing is drawn into")?;
        let key = (vs.name, ps.name, blend, open.format);
        if open.look == Some(key) {
            return Ok(());
        }
        open.look = Some(key);
        if !self.looks.contains_key(&key) {
            self.ensure_layout(ps);
            self.ensure_layout(vs);
            let look = self.shared.look(vs, ps, blend, open.format);
            self.looks.insert(key, look);
        }
        open.pass.set_pipeline(&self.looks[&key]);
        Ok(())
    }

    fn kernel(&mut self, program: &'static Program) {
        if self.kernels.contains_key(program.name) {
            return;
        }
        self.ensure_layout(program);
        let kernel = self.shared.kernel(program);
        self.kernels.insert(program.name, kernel);
    }

    /// Makes a part of the window clear.
    fn erase(&mut self, window: &mut Window, area: Area) {
        let format = window.format;
        let shared = &self.shared;
        let eraser = self.eraser.get_or_insert_with(|| shared.eraser(format));
        let mut pass = begin(&mut window.encoder, &window.render_target_view, wgpu::LoadOp::Load);
        pass.set_scissor_rect(area.left as u32, area.top as u32, area.width(), area.height());
        pass.set_pipeline(eraser);
        pass.draw(0..3, 0..1);
    }

    fn captured<'a>(&self, cache: &'a mut GpuCache, capture: &Rc<Capture>, size: [u32; 2]) -> &'a Captured {
        let id = capture.id();
        let known = cache.captures.iter().position(|known| known.id == id);
        if let Some(index) = known.filter(|&index| cache.captures[index].size == size) {
            return &cache.captures[index];
        }
        let copied = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        let size_there = size.map(|side| side.max(1));
        let picture = texture(&self.device, size_there, 1, self.format, copied | wgpu::TextureUsages::TEXTURE_BINDING);
        let behind = texture(&self.device, size_there, 1, self.format, copied);
        let captured =
            Captured { id, alive: capture.alive_flag(), picture_view: view(&picture), picture, behind, size };
        let index = known.unwrap_or(cache.captures.len());
        match known {
            Some(index) => cache.captures[index] = captured,
            None => cache.captures.push(captured),
        }
        &cache.captures[index]
    }

    fn image(&self, image: &Rc<ImageData>) -> Result<wgpu::TextureView> {
        let mut images = self.images.lock().unwrap_or_else(|e| e.into_inner());
        let key = image.id();
        let entry = images.entry(key);
        if let Entry::Occupied(known) = &entry
            && known.get().0.load(Ordering::Acquire)
        {
            return Ok(known.get().1.clone());
        }
        let (width, height) = (image.width, image.height);
        let pixels = image.pixels();
        if pixels.is_empty() {
            // Pixels were already released after a prior GPU upload (e.g. following device recovery).
            return Ok(self.nothing.clone());
        }
        anyhow::ensure!(
            pixels.len() == 4 * width as usize * height as usize && width > 0 && height > 0,
            "an image of {width}x{height} has {} bytes",
            pixels.len()
        );
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let own = texture(&self.device, [width, height], 1, wgpu::TextureFormat::Bgra8Unorm, usage);
        self.queue.write_texture(
            at(&own, wgpu::Origin3d::ZERO),
            &pixels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * width), rows_per_image: None },
            extent([width, height]),
        );
        drop(pixels);
        let own = view(&own);
        entry.insert_entry((image.alive_flag(), own.clone()));
        #[cfg(target_os = "macos")]
        image.release_pixels();
        Ok(own)
    }
}

fn options(program: &'static Program) -> wgpu::PipelineCompilationOptions<'static> {
    // They set all variables of the part of a pixel shader that runs in a workgroup, of which there are none.
    wgpu::PipelineCompilationOptions { constants: program.wgsl.constants, zero_initialize_workgroup_memory: false }
}

fn begin(
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'static> {
    let color = wgpu::RenderPassColorAttachment {
        view,
        resolve_target: None,
        ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
        depth_slice: None,
    };
    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("uiui"),
        color_attachments: &[Some(color)],
        ..Default::default()
    });
    pass.forget_lifetime()
}

/// The frames being drawn and what is drawn into.
struct Pass<'a> {
    window: &'a mut Window,
    frames: &'a [(&'a Frame, Area)],
    /// The upload shared by these frames.
    batch: usize,
    open: Option<Open>,
}

impl Shared {
    fn new(device: Arc<wgpu::Device>, queue: Arc<wgpu::Queue>) -> Self {
        Self {
            device,
            queue,
            modules: Mutex::new(HashMap::new()),
            layouts: Mutex::new(HashMap::new()),
            looks: Mutex::new(HashMap::new()),
            kernels: Mutex::new(HashMap::new()),
            eraser: Mutex::new(HashMap::new()),
            cancel: AtomicBool::new(false),
        }
    }

    fn module(&self, program: &Program) -> wgpu::ShaderModule {
        let is_vertex = program.stage == Stage::Vertex;
        let key = (program.wgsl.module, is_vertex);
        if let Some(module) = self.modules.lock().unwrap().get(&key) {
            return module.clone();
        }
        let code = shaders::MODULES[program.wgsl.module];
        let code = if is_vertex { code.replace("@group(0)", "@group(1)").into() } else { code.into() };
        let made = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(program.name),
            source: wgpu::ShaderSource::Wgsl(code),
        });
        self.modules.lock().unwrap().entry(key).or_insert(made).clone()
    }

    fn layout(&self, program: &'static Program) -> wgpu::BindGroupLayout {
        if let Some(layout) = self.layouts.lock().unwrap().get(program.name) {
            return layout.clone();
        }
        let visibility = match program.stage {
            Stage::Vertex => wgpu::ShaderStages::VERTEX,
            Stage::Pixel => wgpu::ShaderStages::FRAGMENT,
            Stage::Compute => wgpu::ShaderStages::COMPUTE,
        };
        let entries: Vec<_> = program
            .wgsl
            .bindings
            .iter()
            .map(|(binding, kind)| wgpu::BindGroupLayoutEntry {
                binding: *binding,
                visibility,
                ty: match kind {
                    Binding::Texture => wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    Binding::Sampler => wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    Binding::Buffer => wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    Binding::Written => wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                },
                count: None,
            })
            .collect();
        let made = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(program.name),
            entries: &entries,
        });
        self.layouts.lock().unwrap().entry(program.name).or_insert(made).clone()
    }

    fn look(
        &self,
        vs: &'static Program,
        ps: &'static Program,
        blend: Blend,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let key = (vs.name, ps.name, blend, format);
        if let Some(pipeline) = self.looks.lock().unwrap().get(&key) {
            return pipeline.clone();
        }
        let (vertex, pixel) = (self.module(vs), self.module(ps));
        let groups = [self.layout(ps), self.layout(vs)];
        debug_assert_eq!([group_of(ps), group_of(vs)], [0, 1]);
        let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(ps.name),
            bind_group_layouts: &[Some(&groups[0]), Some(&groups[1])],
            immediate_size: 0,
        });
        let attributes: [wgpu::VertexAttribute; 12] = std::array::from_fn(|index| wgpu::VertexAttribute {
            format: if index == 10 { wgpu::VertexFormat::Uint32x4 } else { wgpu::VertexFormat::Float32x4 },
            offset: 16 * index as u64,
            shader_location: index as u32,
        });
        let shapes = Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<ShapeInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &attributes,
        });
        let has_shapes = std::ptr::eq(vs, &shaders::SHAPE_VS);
        let made = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(ps.name),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &vertex,
                entry_point: Some(vs.wgsl.entry),
                compilation_options: Default::default(),
                buffers: if has_shapes { std::slice::from_ref(&shapes) } else { &[] },
            },
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &pixel,
                entry_point: Some(ps.wgsl.entry),
                compilation_options: options(ps),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: blend_state(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.looks.lock().unwrap().entry(key).or_insert(made).clone()
    }

    fn kernel(&self, program: &'static Program) -> wgpu::ComputePipeline {
        if let Some(kernel) = self.kernels.lock().unwrap().get(program.name) {
            return kernel.clone();
        }
        let (module, group) = (self.module(program), self.layout(program));
        let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(program.name),
            bind_group_layouts: &[Some(&group)],
            immediate_size: 0,
        });
        let made = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(program.name),
            layout: Some(&layout),
            module: &module,
            entry_point: Some(program.wgsl.entry),
            compilation_options: options(program),
            cache: None,
        });
        self.kernels.lock().unwrap().entry(program.name).or_insert(made).clone()
    }

    fn eraser(&self, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        if let Some(eraser) = self.eraser.lock().unwrap().get(&format) {
            return eraser.clone();
        }
        const CODE: &str = "@vertex fn corner(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
                return vec4f(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0, 0.0, 1.0);
            }
            @fragment fn nothing() -> @location(0) vec4f { return vec4f(0.0); }";
        let source = wgpu::ShaderSource::Wgsl(CODE.into());
        let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("eraser"), source });
        let made = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("eraser"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("corner"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("nothing"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        self.eraser.lock().unwrap().entry(format).or_insert(made).clone()
    }

    #[cfg(target_os = "macos")]
    fn warm_first_frame(&self, color: wgpu::TextureFormat) {
        let over = Blend::Mode(CompositingMode::SourceOver);
        let rep = Blend::Replace;
        let sv = &shaders::SURFACE_VS;
        let shv = &shaders::SHAPE_VS;
        for (vs, ps, blend, format) in [
            (shv, &shaders::SHAPE_PS, over, color),
            (shv, &shaders::SHAPE_INSIDE_PS, over, color),
            (sv, &shaders::SURFACE_PS, over, color),
            (sv, &shaders::DOWNSAMPLE_PS, rep, color),
            (sv, &shaders::GAUSSIAN_BLUR_PS, rep, color),
            (sv, &shaders::ENLARGED_INSIDE_PS, over, color),
            (sv, &shaders::GLASS_BACKGROUND_ELEMENT_PS[6], over, color),
            (sv, &shaders::GLASS_FOREGROUND_ELEMENT_PS, over, color),
            (sv, &shaders::HIGHLIGHT_PS, over, color),
            (sv, &shaders::BACKDROP_MATRIX_PS, over, color),
            (sv, &shaders::DISPLACEMENT_PS, rep, wgpu::TextureFormat::Rgba16Float),
            (sv, &shaders::DISPLACEMENT_MAP_PS, rep, color),
        ] {
            if self.cancel.load(Ordering::Relaxed) {
                return;
            }
            self.look(vs, ps, blend, format);
        }
        self.kernel(&shaders::CHAIN_MIRROR_CS);
        self.kernel(&shaders::CHAIN_DOWNSAMPLE_CS);
    }

    /// Precompiles pipelines in the background so opening menus, search, or popovers for the first
    /// time does not stall the UI thread. On OpenGL drivers that defer hardware PSO compilation
    /// until first draw (such as Mesa D3D12), also issues a 1x1 dummy draw per unique program.
    fn spawn_warmup(self: &Arc<Self>, format: wgpu::TextureFormat, is_gl: bool) {
        let shared = Arc::clone(self);
        let _ = std::thread::Builder::new().name("uiui-warmup".into()).spawn(move || {
            // Let the first frame render immediately, and let short-lived test windows drop without work.
            for _ in 0..10 {
                if shared.cancel.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            shared.run_warmup(format, is_gl);
        });
    }

    fn run_warmup(&self, color: wgpu::TextureFormat, is_gl: bool) {
        let field = wgpu::TextureFormat::Rgba16Float;
        let over = Blend::Mode(CompositingMode::SourceOver);
        let out = Blend::Mode(CompositingMode::DestinationOut);
        let inside = Blend::Mode(CompositingMode::DestinationIn);
        let rep = Blend::Replace;
        let under = Blend::Under;

        let sv = &shaders::SURFACE_VS;
        let shv = &shaders::SHAPE_VS;
        let dv = &shaders::DUST_VS;

        // Ordered so menus, popovers, dropdowns, search, and morphing glass warm up first.
        let looks: &[(&'static Program, &'static Program, Blend, wgpu::TextureFormat)] = &[
            (sv, &shaders::FIELD_PS, rep, field),
            (sv, &shaders::FIELD_BLUR_PS, rep, field),
            (sv, &shaders::FIELD_RESOLVE_PS, rep, field),
            (sv, &shaders::GLASS_BACKGROUND_FIELD_PS[7], over, color),
            (sv, &shaders::GLASS_BACKGROUND_FIELD_PS[6], over, color),
            (sv, &shaders::GLASS_BACKGROUND_ELEMENT_PS[7], over, color),
            (sv, &shaders::GLASS_BACKGROUND_ELEMENT_PS[6], over, color),
            (sv, &shaders::GLASS_FOREGROUND_FIELD_PS, over, color),
            (sv, &shaders::GLASS_FOREGROUND_ELEMENT_PS, over, color),
            (sv, &shaders::DISPLACEMENT_PS, rep, field),
            (sv, &shaders::DISPLACEMENT_MAP_PS, rep, color),
            (sv, &shaders::GAUSSIAN_BLUR_PS, rep, color),
            (sv, &shaders::HIGHLIGHT_PS, over, color),
            (sv, &shaders::LIGHT_PS, over, color),
            (sv, &shaders::DOWNSAMPLE_PS, rep, color),
            (sv, &shaders::SURFACE_PS, over, color),
            (sv, &shaders::SURFACE_PS, rep, color),
            (sv, &shaders::SURFACE_PS, inside, color),
            (sv, &shaders::SURFACE_PS, out, color),
            (sv, &shaders::SURFACE_INSIDE_PS, over, color),
            (sv, &shaders::SURFACE_INSIDE_PS, rep, color),
            (sv, &shaders::SURFACE_INSIDE_PS, inside, color),
            (sv, &shaders::SURFACE_INSIDE_PS, out, color),
            (sv, &shaders::ENLARGED_PS, over, color),
            (sv, &shaders::ENLARGED_PS, rep, color),
            (sv, &shaders::ENLARGED_INSIDE_PS, over, color),
            (sv, &shaders::ENLARGED_INSIDE_PS, rep, color),
            (sv, &shaders::BACKDROP_MATRIX_PS, over, color),
            (sv, &shaders::COLOR_MATRIX_PS, rep, color),
            (shv, &shaders::SHAPE_PS, over, color),
            (shv, &shaders::SHAPE_PS, out, color),
            (shv, &shaders::SHAPE_PS, inside, color),
            (shv, &shaders::SHAPE_PS, under, color),
            (shv, &shaders::SHAPE_INSIDE_PS, over, color),
            (shv, &shaders::SHAPE_INSIDE_PS, out, color),
            (shv, &shaders::SHAPE_INSIDE_PS, inside, color),
            (shv, &shaders::SHAPE_INSIDE_PS, under, color),
            (sv, &shaders::GLASS_BACKGROUND_ELEMENT_PS[2], over, color),
            (sv, &shaders::GLASS_BACKGROUND_ELEMENT_PS[4], over, color),
            (sv, &shaders::GLASS_BACKGROUND_ELEMENT_PS[0], over, color),
            (sv, &shaders::GLASS_BACKGROUND_FIELD_PS[2], over, color),
            (sv, &shaders::GLASS_BACKGROUND_FIELD_PS[4], over, color),
            (sv, &shaders::GLASS_BACKGROUND_FIELD_PS[0], over, color),
            (sv, &shaders::GLASS_BACKGROUND_ELEMENT_PS[5], over, color),
            (sv, &shaders::GLASS_BACKGROUND_ELEMENT_PS[3], over, color),
            (sv, &shaders::GLASS_BACKGROUND_ELEMENT_PS[1], over, color),
            (sv, &shaders::GLASS_BACKGROUND_FIELD_PS[5], over, color),
            (sv, &shaders::GLASS_BACKGROUND_FIELD_PS[3], over, color),
            (sv, &shaders::GLASS_BACKGROUND_FIELD_PS[1], over, color),
            (dv, &shaders::DUST_PS, over, color),
        ];

        let gl_dummy = is_gl.then(|| GlWarmup::new(&self.device, color));
        let mut drawn: HashSet<(&'static str, &'static str, wgpu::TextureFormat)> = HashSet::new();

        for &(vs, ps, blend, format) in looks {
            if self.cancel.load(Ordering::Relaxed) {
                return;
            }
            let pipeline = self.look(vs, ps, blend, format);
            if let Some(dummy) = &gl_dummy
                && drawn.insert((vs.name, ps.name, format))
            {
                dummy.draw(self, &pipeline, vs, ps, format);
                std::thread::sleep(Duration::from_millis(4));
            }
        }

        if self.cancel.load(Ordering::Relaxed) {
            return;
        }
        let eraser = self.eraser(color);
        if let Some(dummy) = &gl_dummy {
            dummy.draw_eraser(&self.device, &self.queue, &eraser);
            std::thread::sleep(Duration::from_millis(4));
        }

        for program in [&shaders::CHAIN_MIRROR_CS, &shaders::CHAIN_DOWNSAMPLE_CS] {
            if self.cancel.load(Ordering::Relaxed) {
                return;
            }
            let kernel = self.kernel(program);
            if let Some(dummy) = &gl_dummy {
                dummy.dispatch(self, &kernel, program);
                std::thread::sleep(Duration::from_millis(4));
            }
        }
    }
}

/// Tiny offscreen 1x1 targets and zeroed bindings used on OpenGL to trigger deferred driver PSO
/// compilation off the main render path.
struct GlWarmup {
    color_view: wgpu::TextureView,
    field_view: wgpu::TextureView,
    sampled_view: wgpu::TextureView,
    storage_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    storage: wgpu::Buffer,
    vertex: wgpu::Buffer,
}

impl GlWarmup {
    fn new(device: &wgpu::Device, color: wgpu::TextureFormat) -> Self {
        let color_tex = texture(device, [1, 1], 1, color, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let field_tex =
            texture(device, [1, 1], 1, wgpu::TextureFormat::Rgba16Float, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let sampled_tex =
            texture(device, [1, 1], 1, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::TEXTURE_BINDING);
        let storage_tex =
            texture(device, [1, 1], 1, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::STORAGE_BINDING);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("uiui-warmup"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let storage = buffer(device, 4096, wgpu::BufferUsages::STORAGE);
        let vertex = buffer(device, 4096, wgpu::BufferUsages::VERTEX);
        Self {
            color_view: view(&color_tex),
            field_view: view(&field_tex),
            sampled_view: view(&sampled_tex),
            storage_view: view(&storage_tex),
            sampler,
            storage,
            vertex,
        }
    }

    fn bind_group(&self, shared: &Shared, program: &'static Program) -> wgpu::BindGroup {
        let layout = shared.layout(program);
        let entries: Vec<_> = program
            .wgsl
            .bindings
            .iter()
            .map(|(binding, kind)| {
                let resource = match kind {
                    Binding::Texture => wgpu::BindingResource::TextureView(&self.sampled_view),
                    Binding::Written => wgpu::BindingResource::TextureView(&self.storage_view),
                    Binding::Sampler => wgpu::BindingResource::Sampler(&self.sampler),
                    Binding::Buffer => self.storage.as_entire_binding(),
                };
                wgpu::BindGroupEntry { binding: *binding, resource }
            })
            .collect();
        shared.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(program.name),
            layout: &layout,
            entries: &entries,
        })
    }

    fn draw(
        &self,
        shared: &Shared,
        pipeline: &wgpu::RenderPipeline,
        vs: &'static Program,
        ps: &'static Program,
        format: wgpu::TextureFormat,
    ) {
        let pixel = self.bind_group(shared, ps);
        let vertex = self.bind_group(shared, vs);
        let target = if format == wgpu::TextureFormat::Rgba16Float { &self.field_view } else { &self.color_view };
        let mut encoder = shared.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = begin(&mut encoder, target, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &pixel, &[]);
            pass.set_bind_group(1, &vertex, &[]);
            if std::ptr::eq(vs, &shaders::SHAPE_VS) {
                pass.set_vertex_buffer(0, self.vertex.slice(..));
            }
            pass.draw(0..4, 0..1);
        }
        shared.queue.submit(std::iter::once(encoder.finish()));
    }

    fn draw_eraser(&self, device: &wgpu::Device, queue: &wgpu::Queue, pipeline: &wgpu::RenderPipeline) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = begin(&mut encoder, &self.color_view, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT));
            pass.set_pipeline(pipeline);
            pass.draw(0..3, 0..1);
        }
        queue.submit(std::iter::once(encoder.finish()));
    }

    fn dispatch(&self, shared: &Shared, kernel: &wgpu::ComputePipeline, program: &'static Program) {
        let group = self.bind_group(shared, program);
        let mut encoder = shared.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut compute = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            compute.set_pipeline(kernel);
            compute.set_bind_group(0, &group, &[]);
            compute.dispatch_workgroups(1, 1, 1);
        }
        shared.queue.submit(std::iter::once(encoder.finish()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_have_independent_aligned_ranges_even_for_empty_tables() {
        let slot = SLOT as usize;
        let mut frame = Frame::default();
        frame.slots.resize(3, [0; crate::frame::SLOT_WORDS]);
        frame.elements.resize(12, crate::field::ElementRow::default());
        let a = Offsets::new(&frame, 0);
        let b = Offsets::new(&Frame::default(), a.end);
        assert_eq!(a.clips, 3 * slot);
        assert!(a.elements > a.clips);
        assert!(a.shapes - a.elements >= bytes(&frame.elements).len());
        assert!(a.shapes < b.slots && b.slots < b.clips && b.clips < b.elements && b.elements < b.shapes);
        for offset in [a.slots, a.clips, a.elements, a.shapes, b.slots, b.clips, b.elements, b.shapes, b.end] {
            assert_eq!(offset % slot, 0);
        }
    }

    #[test]
    fn surface_bytes_accounts_for_format_and_mips() {
        assert_eq!(surface_bytes(Format::Color, [100, 50], 1), 100 * 50 * 4);
        assert_eq!(surface_bytes(Format::Field, [100, 50], 1), 100 * 50 * 8);
        assert_eq!(surface_bytes(Format::Chain, [8, 8], 3), (8 * 8 + 4 * 4 + 2 * 2) * 4);
    }
}
