//! Runs the commands of a [`Frame`] with wgpu, on systems without Direct3D. It does what `d3d11.rs` does.

use crate::Take;
use crate::frame::{
    Area, Blend, Command, Format, Frame, Quad, ShapeInstance, Slot, Surface, SurfaceId, Texture, WINDOW,
};
use crate::layer::{Capture, CompositingMode, ImageData};
use crate::order::{Kind, Step, TurnList};
use anyhow::{Context as _, Result};
use gpui_renderer_wgpu::{WgpuRenderPassContext as Window, wgpu};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::mem::size_of;
use std::rc::{Rc, Weak};
use uiui_shaders::{self as shaders, Binding, Program, Stage};

const SLOT: u64 = size_of::<Slot>() as u64;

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
            backend.captures.retain(|captured| captured.capture.strong_count() > 0);
            let captured = backend.captured(capture, [area.width(), area.height()]);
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
    capture: Weak<Capture>,
    picture: wgpu::Texture,
    picture_view: wgpu::TextureView,
    /// What the window showed before.
    behind: wgpu::Texture,
    size: [u32; 2],
}

/// How a program is told what it reads.
struct Layout {
    bindings: &'static [(u32, Binding)],
    group: wgpu::BindGroupLayout,
}

/// A way to draw, by the names of its shaders, its blending and the format of its target.
type Look = (&'static str, &'static str, Blend, wgpu::TextureFormat);

struct Backend {
    device: std::sync::Arc<wgpu::Device>,
    queue: std::sync::Arc<wgpu::Queue>,
    /// That of the window.
    format: wgpu::TextureFormat,
    /// By their number and whether they are for vertices, whose resources have a group of their own.
    modules: HashMap<(usize, bool), wgpu::ShaderModule>,
    layouts: HashMap<&'static str, Layout>,
    looks: HashMap<Look, wgpu::RenderPipeline>,
    kernels: HashMap<&'static str, wgpu::ComputePipeline>,
    eraser: Option<wgpu::RenderPipeline>,
    sampler: wgpu::Sampler,
    /// Stands where a shape or a layer has no texture.
    nothing: wgpu::TextureView,
    /// One set for everything that is drawn before the frame is sent off.
    tables: Vec<Tables>,
    next_tables: usize,
    frame: u64,
    surfaces: Vec<Pooled>,
    images: HashMap<usize, (Weak<ImageData>, wgpu::TextureView)>,
    captures: Vec<Captured>,
    turns: TurnList,
    surface_offsets: Vec<usize>,
    last_turn: Vec<usize>,
    places: Vec<Option<usize>>,
}

/// The data of a frame.
struct Tables {
    slots: wgpu::Buffer,
    clips: wgpu::Buffer,
    elements: wgpu::Buffer,
    shapes: wgpu::Buffer,
    idle: u32,
}

struct Pooled {
    format: Format,
    size: [u32; 2],
    levels: u32,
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

impl Tables {
    fn new(device: &wgpu::Device) -> Self {
        let table = || buffer(device, 0, wgpu::BufferUsages::STORAGE);
        let shapes = buffer(device, 0, wgpu::BufferUsages::VERTEX);
        Self { slots: table(), clips: table(), elements: table(), shapes, idle: 0 }
    }

    fn fill(&mut self, window: &Window, frame: &Frame) {
        let put = |own: &mut wgpu::Buffer, data: &[u8]| {
            if own.size() < data.len() as u64 {
                *own = buffer(&window.device, data.len(), own.usage());
            }
            if !data.is_empty() {
                window.queue.write_buffer(own, 0, data);
            }
        };
        put(&mut self.slots, bytes(&frame.slots));
        put(&mut self.clips, bytes(&frame.clips));
        put(&mut self.elements, bytes(&frame.elements));
        put(&mut self.shapes, bytes(&frame.shapes));
        let target = [0.0, 0.0, window.size.width.0 as f32, window.size.height.0 as f32];
        window.queue.write_buffer(&self.slots, u64::from(frame.surfaces[WINDOW].target) * SLOT, bytes(&target));
        self.idle = 0;
    }

    fn slot(&self, slot: u32) -> wgpu::BindingResource<'_> {
        let size = std::num::NonZeroU64::new(SLOT);
        wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &self.slots, offset: u64::from(slot) * SLOT, size })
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

impl Backend {
    fn new(window: &Window) -> Self {
        let device = window.device.clone();
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("uiui"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let nothing =
            texture(&device, [1, 1], 1, wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureUsages::TEXTURE_BINDING);
        Self {
            queue: window.queue.clone(),
            format: window.format,
            modules: HashMap::new(),
            layouts: HashMap::new(),
            looks: HashMap::new(),
            kernels: HashMap::new(),
            eraser: None,
            sampler,
            nothing: view(&nothing),
            tables: Vec::new(),
            next_tables: 0,
            frame: 0,
            surfaces: Vec::new(),
            images: HashMap::new(),
            captures: Vec::new(),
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
        if self.format != window.format {
            self.format = window.format;
            self.surfaces.clear();
            self.captures.clear();
        }
        if self.frame != window.frame {
            self.frame = window.frame;
            self.next_tables = 0;
            self.tidy();
        }
        // What is written to a buffer is there before the whole frame, so each one is used once.
        let first = self.next_tables;
        self.next_tables += frames.len();
        while self.tables.len() < self.next_tables {
            self.tables.push(Tables::new(&self.device));
        }
        for ((frame, _), tables) in frames.iter().zip(&mut self.tables[first..]) {
            tables.fill(window, frame);
        }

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
        let mut pass = Pass { window, frames, first, open: None };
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
                        self.places[slot] = Some(self.take(&frames[frame].0.surfaces[surface]));
                    }
                }
                if *kind == Kind::Blur {
                    self.chains(&mut pass, steps)?;
                } else {
                    for step in steps {
                        self.command(&mut pass, step.frame, of(step))?;
                    }
                }
                for (frame, surface) in needed {
                    let slot = self.surface_offsets[frame] + surface;
                    if self.last_turn[slot] == index
                        && let Some(place) = self.places[slot]
                    {
                        self.surfaces[place].used = false;
                    }
                }
            }
            Ok(())
        })();
        self.turns = turns;
        self.surfaces.iter_mut().for_each(|surface| surface.used = false);
        result
    }

    /// Finds a free surface or makes one.
    fn take(&mut self, wanted: &Surface) -> usize {
        let is_same = |pooled: &Pooled| {
            !pooled.used
                && pooled.format == wanted.format
                && pooled.size == wanted.size
                && pooled.levels == wanted.levels
        };
        let index = self.surfaces.iter().position(is_same).unwrap_or_else(|| {
            let usage = match wanted.format {
                Format::Chain => wgpu::TextureUsages::STORAGE_BINDING,
                _ => wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
            };
            let usage = usage | wgpu::TextureUsages::TEXTURE_BINDING;
            let texture = texture(&self.device, wanted.size, wanted.levels, self.pixels(wanted.format), usage);
            let level_views = (0..wanted.levels).map(|level| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            });
            self.surfaces.push(Pooled {
                format: wanted.format,
                size: wanted.size,
                levels: wanted.levels,
                level_views: level_views.collect(),
                all: view(&texture),
                texture,
                used: false,
                idle: 0,
            });
            self.surfaces.len() - 1
        });
        self.surfaces[index].used = true;
        self.surfaces[index].idle = 0;
        index
    }

    /// Lets go of what has not been needed for a while.
    fn tidy(&mut self) {
        const KEPT_FRAMES: u32 = 240;
        self.surfaces.iter_mut().for_each(|surface| surface.idle += 1);
        self.surfaces.retain(|surface| surface.idle <= KEPT_FRAMES);
        self.tables.iter_mut().for_each(|tables| tables.idle += 1);
        while self.tables.last().is_some_and(|tables| tables.idle > KEPT_FRAMES) {
            self.tables.pop();
        }
        self.images.retain(|_, (image, _)| image.strong_count() > 0);
        self.captures.retain(|captured| captured.capture.strong_count() > 0);
    }

    fn pooled(&self, frame: usize, surface: SurfaceId) -> Result<&Pooled> {
        let place = self.places[self.surface_offsets[frame] + surface].context("the window can't be read directly")?;
        Ok(&self.surfaces[place])
    }

    fn command(&mut self, pass: &mut Pass, frame: usize, command: &Command) -> Result<()> {
        match command {
            Command::Clear(surface) => self.open(pass, frame, *surface, true)?,
            Command::Copy { from, to } => {
                pass.open = None;
                let held = from.intersection(whole(pass.window));
                if held != *from {
                    // The window became smaller after the frame was made.
                    self.open(pass, frame, *to, true)?;
                    pass.open = None;
                }
                if !held.is_empty() {
                    let place = wgpu::Origin3d { x: held.left as u32, y: held.top as u32, z: 0 };
                    let within =
                        wgpu::Origin3d { x: (held.left - from.left) as u32, y: (held.top - from.top) as u32, z: 0 };
                    let to = &self.pooled(frame, *to)?.texture;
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
                    Texture::Capture(capture) => Some(self.captured(capture, capture.size.get()).picture_view.clone()),
                };
                let shown = shown.unwrap_or_else(|| self.nothing.clone());
                let program = if *is_inside { &shaders::SHAPE_INSIDE_PS } else { &shaders::SHAPE_PS };
                self.open(pass, frame, *target, false)?;
                self.look(pass, &shaders::SHAPE_VS, program, *blend)?;
                let bound = pass.frames[frame].0.surfaces[*target].target;
                let tables = &self.tables[pass.first + frame];
                let vertex = self.group(&shaders::SHAPE_VS, tables, bound, |_| None, |_| None)?;
                let pixel = self.group(program, tables, bound, |_| Some(&shown), |_| None)?;
                let open = pass.open.as_mut().context("nothing is drawn into")?;
                open.pass.set_bind_group(0, &pixel, &[]);
                open.pass.set_bind_group(1, &vertex, &[]);
                open.pass.set_vertex_buffer(0, tables.shapes.slice(..));
                open.pass.draw(0..4, *first..first + count);
            }
            Command::Quad(quad) => self.quad(pass, frame, quad)?,
            Command::Dust { target, picture, place, count, blend, .. } => {
                let shown = self.captured(picture, picture.size.get()).picture_view.clone();
                self.open(pass, frame, *target, false)?;
                self.look(pass, &shaders::DUST_VS, &shaders::DUST_PS, *blend)?;
                let bound = pass.frames[frame].0.surfaces[*target].target;
                let tables = &self.tables[pass.first + frame];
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

    fn quad(&mut self, pass: &mut Pass, frame: usize, quad: &Quad) -> Result<()> {
        self.open(pass, frame, quad.target, false)?;
        self.look(pass, &shaders::SURFACE_VS, quad.program, quad.blend)?;
        let bound = pass.frames[frame].0.surfaces[quad.target].target;
        let tables = &self.tables[pass.first + frame];
        let views = quad.textures.iter().map(|(number, surface)| Ok((*number, &self.pooled(frame, *surface)?.all)));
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
    fn chains(&mut self, pass: &mut Pass, steps: &[Step]) -> Result<()> {
        pass.open = None;
        for program in [&shaders::CHAIN_MIRROR_CS, &shaders::CHAIN_DOWNSAMPLE_CS] {
            self.kernel(program);
        }
        let mut compute = pass.window.encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        for level in 0.. {
            let program = if level == 0 { &shaders::CHAIN_MIRROR_CS } else { &shaders::CHAIN_DOWNSAMPLE_CS };
            compute.set_pipeline(&self.kernels[program.name]);
            let mut any = false;
            for step in steps {
                let Command::Chain { source, output, mirror, size, levels } =
                    &pass.frames[step.frame].0.commands[step.command]
                else {
                    continue;
                };
                let output = self.pooled(step.frame, *output)?;
                let (read, slot, size) = match level {
                    0 => (&self.pooled(step.frame, *source)?.all, *mirror, *size),
                    _ => match levels.get(level - 1) {
                        Some((slot, size)) => (&output.level_views[level - 1], *slot, *size),
                        None => continue,
                    },
                };
                any = true;
                let tables = &self.tables[pass.first + step.frame];
                let written = &output.level_views[level];
                let view = |number| Some(if number == 1 { written } else { read });
                let group = self.group(program, tables, 0, view, |_| Some(slot))?;
                compute.set_bind_group(0, &group, &[]);
                compute.dispatch_workgroups(size[0].div_ceil(16), size[1].div_ceil(16), 1);
            }
            if !any {
                break;
            }
        }
        Ok(())
    }

    /// Begins to draw into the window or a surface of a frame.
    fn open(&self, pass: &mut Pass, frame: usize, target: SurfaceId, clears: bool) -> Result<()> {
        if !clears && pass.open.as_ref().is_some_and(|open| open.target == (frame, target)) {
            return Ok(());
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
            let pooled = self.pooled(frame, target)?;
            let [width, height] = pooled.size;
            let all = Area { left: 0, top: 0, right: width as i32, bottom: height as i32 };
            (&pooled.level_views[0], self.pixels(pooled.format), pooled.size, all)
        };
        let load = if clears { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load };
        let mut own = begin(&mut pass.window.encoder, view, load);
        own.set_viewport(0.0, 0.0, size[0] as f32, size[1] as f32, 0.0, 1.0);
        let seen = if seen.is_empty() { Area { left: 0, top: 0, right: 0, bottom: 0 } } else { seen };
        own.set_scissor_rect(seen.left as u32, seen.top as u32, seen.width(), seen.height());
        pass.open = Some(Open { target: (frame, target), format, pass: own });
        Ok(())
    }

    fn module(&mut self, program: &Program) -> wgpu::ShaderModule {
        let is_vertex = program.stage == Stage::Vertex;
        let module = self.modules.entry((program.wgsl.module, is_vertex)).or_insert_with(|| {
            let code = shaders::MODULES[program.wgsl.module];
            let code = if is_vertex { code.replace("@group(0)", "@group(1)").into() } else { code.into() };
            self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(program.name),
                source: wgpu::ShaderSource::Wgsl(code),
            })
        });
        module.clone()
    }

    fn layout(&mut self, program: &'static Program) -> wgpu::BindGroupLayout {
        let layout = self.layouts.entry(program.name).or_insert_with(|| {
            let visibility = match program.stage {
                Stage::Vertex => wgpu::ShaderStages::VERTEX,
                Stage::Pixel => wgpu::ShaderStages::FRAGMENT,
                Stage::Compute => wgpu::ShaderStages::COMPUTE,
            };
            let entries = program.wgsl.bindings.iter().map(|(binding, kind)| wgpu::BindGroupLayoutEntry {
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
            });
            let entries: Vec<_> = entries.collect();
            let group = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(program.name),
                entries: &entries,
            });
            Layout { bindings: program.wgsl.bindings, group }
        });
        layout.group.clone()
    }

    /// Everything a program reads. Its tables have the same numbers in all of them.
    fn group<'a>(
        &'a self,
        program: &'static Program,
        tables: &'a Tables,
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
                (Binding::Buffer, 21) => tables.clips.as_entire_binding(),
                (Binding::Buffer, 22) => tables.elements.as_entire_binding(),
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
        if !self.looks.contains_key(&key) {
            let look = self.new_look(vs, ps, blend, open.format);
            self.looks.insert(key, look);
        }
        open.pass.set_pipeline(&self.looks[&key]);
        Ok(())
    }

    fn new_look(
        &mut self,
        vs: &'static Program,
        ps: &'static Program,
        blend: Blend,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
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
        self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
        })
    }

    fn kernel(&mut self, program: &'static Program) {
        if self.kernels.contains_key(program.name) {
            return;
        }
        let (module, group) = (self.module(program), self.layout(program));
        let layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(program.name),
            bind_group_layouts: &[Some(&group)],
            immediate_size: 0,
        });
        let kernel = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(program.name),
            layout: Some(&layout),
            module: &module,
            entry_point: Some(program.wgsl.entry),
            compilation_options: options(program),
            cache: None,
        });
        self.kernels.insert(program.name, kernel);
    }

    /// Makes a part of the window clear.
    fn erase(&mut self, window: &mut Window, area: Area) {
        const CODE: &str = "@vertex fn corner(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
                return vec4f(f32(index & 1u) * 4.0 - 1.0, f32(index >> 1u) * 4.0 - 1.0, 0.0, 1.0);
            }
            @fragment fn nothing() -> @location(0) vec4f { return vec4f(0.0); }";
        let format = window.format;
        let eraser = self.eraser.get_or_insert_with(|| {
            let source = wgpu::ShaderSource::Wgsl(CODE.into());
            let module =
                self.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("eraser"), source });
            self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
            })
        });
        let mut pass = begin(&mut window.encoder, &window.render_target_view, wgpu::LoadOp::Load);
        pass.set_scissor_rect(area.left as u32, area.top as u32, area.width(), area.height());
        pass.set_pipeline(eraser);
        pass.draw(0..3, 0..1);
    }

    fn captured(&mut self, capture: &Rc<Capture>, size: [u32; 2]) -> &Captured {
        let known = self.captures.iter().position(|known| std::ptr::eq(known.capture.as_ptr(), Rc::as_ptr(capture)));
        if let Some(index) = known.filter(|&index| self.captures[index].size == size) {
            return &self.captures[index];
        }
        let copied = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        let size_there = size.map(|side| side.max(1));
        let picture = texture(&self.device, size_there, 1, self.format, copied | wgpu::TextureUsages::TEXTURE_BINDING);
        let behind = texture(&self.device, size_there, 1, self.format, copied);
        let captured =
            Captured { capture: Rc::downgrade(capture), picture_view: view(&picture), picture, behind, size };
        let index = known.unwrap_or(self.captures.len());
        match known {
            Some(index) => self.captures[index] = captured,
            None => self.captures.push(captured),
        }
        &self.captures[index]
    }

    fn image(&mut self, image: &Rc<ImageData>) -> Result<wgpu::TextureView> {
        let key = Rc::as_ptr(image) as usize;
        let entry = self.images.entry(key);
        if let Entry::Occupied(known) = &entry
            && known.get().0.strong_count() > 0
        {
            return Ok(known.get().1.clone());
        }
        let (width, height) = (image.width, image.height);
        anyhow::ensure!(
            image.pixels.len() == 4 * width as usize * height as usize && width > 0 && height > 0,
            "an image of {width}x{height} has {} bytes",
            image.pixels.len()
        );
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let own = texture(&self.device, [width, height], 1, wgpu::TextureFormat::Bgra8Unorm, usage);
        self.queue.write_texture(
            at(&own, wgpu::Origin3d::ZERO),
            &image.pixels,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * width), rows_per_image: None },
            extent([width, height]),
        );
        let own = view(&own);
        entry.insert_entry((Rc::downgrade(image), own.clone()));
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
    /// The tables of the first frame.
    first: usize,
    open: Option<Open>,
}
