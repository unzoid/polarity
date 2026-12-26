//! Runs the commands of a [`Frame`] on the Direct3D 11 device GPUI draws its window with.

use crate::frame::{Area, Blend, Command, Format, Frame, Quad, SLOT_WORDS, Slot, Surface, SurfaceId, Texture, WINDOW};
use crate::layer::{Capture, CompositingMode, ImageData};
use crate::order::{Kind, Step, TurnList};
use crate::{Below, Light, Take};
use anyhow::{Context as _, Result};
use gpui_renderer_d3d11::D3D11RenderPassContext;
use std::collections::HashMap;
use std::mem::size_of;
use std::rc::{Rc, Weak};
use uiui_shaders::{self as shaders, Program};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::{
    D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, D3D11_SRV_DIMENSION_BUFFEREX, D3D11_SRV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface as _, s};

/// What the pixel shader of a [`Quad`] reads is in the registers below this one, where those of a frame begin.
const QUAD_REGISTERS: usize = 20;

/// Draws frames into the window, the first at the bottom. Pixels outside of the area that comes with a
/// frame keep what they show.
pub(crate) fn run(context: &D3D11RenderPassContext, frames: &[(&Frame, Area)]) -> Result<()> {
    context.resources(|| Backend::new(&context.device, &context.device_context))?.run(context, frames)
}

/// Begins or ends what [`crate::capture`] does.
pub(crate) fn run_capture(
    context: &D3D11RenderPassContext,
    capture: &Rc<Capture>,
    area: Area,
    take: Take,
) -> Result<()> {
    let window = Area { left: 0, top: 0, right: context.size.width.0, bottom: context.size.height.0 };
    let held = area.intersection(window);
    if held.is_empty() {
        return Ok(());
    }
    let mut backend = context.resources(|| Backend::new(&context.device, &context.device_context))?;
    backend.captures.retain(|captured| captured.capture.strong_count() > 0);
    let captured = backend.captured(capture, [area.width(), area.height()])?;
    let within = D3D11_BOX {
        left: (held.left - area.left) as u32,
        top: (held.top - area.top) as u32,
        front: 0,
        right: (held.right - area.left) as u32,
        bottom: (held.bottom - area.top) as u32,
        back: 1,
    };
    let place = D3D11_BOX {
        left: held.left as u32,
        top: held.top as u32,
        right: held.right as u32,
        bottom: held.bottom as u32,
        ..within
    };
    let ends = take == Take::End;
    let taken = if ends { &captured.picture } else { &captured.behind };
    let (to, frame, device) = (&captured.behind, &context.render_target, &context.device_context);
    // SAFETY: the boxes lie inside of the window and the surfaces are at least as large.
    unsafe {
        device.CopySubresourceRegion(taken, 0, within.left, within.top, 0, frame, 0, Some(&place));
        if ends {
            device.CopySubresourceRegion(frame, 0, place.left, place.top, 0, to, 0, Some(&within));
        } else if take == Take::Clear {
            let cleared = RECT { left: held.left, top: held.top, right: held.right, bottom: held.bottom };
            if let Some(device1) = &backend.context1 {
                device1.ClearView(&context.render_target_view, &[0.0; 4], Some(&[cleared]));
            } else {
                let device1: ID3D11DeviceContext1 = device.cast()?;
                device1.ClearView(&context.render_target_view, &[0.0; 4], Some(&[cleared]));
            }
        }
    }
    Ok(())
}

/// The surfaces of a [`Capture`].
struct Captured {
    capture: Weak<Capture>,
    picture: ID3D11Texture2D,
    picture_view: ID3D11ShaderResourceView,
    /// What the window showed before (copy-only; needs no SRV or RTV).
    behind: ID3D11Texture2D,
    size: [u32; 2],
}

#[derive(Default)]
struct Shaders {
    vertex: HashMap<usize, ID3D11VertexShader>,
    pixel: HashMap<usize, ID3D11PixelShader>,
    compute: HashMap<usize, ID3D11ComputeShader>,
}

impl Shaders {
    fn vertex_and_pixel(
        &mut self,
        device: &ID3D11Device,
        vs: &'static Program,
        ps: &'static Program,
    ) -> Result<(&ID3D11VertexShader, &ID3D11PixelShader)> {
        let vertex = match self.vertex.entry(vs.name.as_ptr() as usize) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let mut shader = None;
                // SAFETY: the code was compiled for this stage.
                unsafe { device.CreateVertexShader(vs.dxbc, None, Some(&mut shader)).context(vs.name)? };
                entry.insert(made(shader)?)
            }
        };
        let pixel = match self.pixel.entry(ps.name.as_ptr() as usize) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let mut shader = None;
                // SAFETY: the code was compiled for this stage.
                unsafe { device.CreatePixelShader(ps.dxbc, None, Some(&mut shader)).context(ps.name)? };
                entry.insert(made(shader)?)
            }
        };
        Ok((vertex, pixel))
    }

    fn compute(&mut self, device: &ID3D11Device, program: &'static Program) -> Result<&ID3D11ComputeShader> {
        let key = program.name.as_ptr() as usize;
        match self.compute.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => Ok(entry.into_mut()),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let mut shader = None;
                // SAFETY: the code was compiled for this stage.
                unsafe { device.CreateComputeShader(program.dxbc, None, Some(&mut shader)).context(program.name)? };
                Ok(entry.insert(made(shader)?))
            }
        }
    }
}

struct Backend {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    context1: Option<ID3D11DeviceContext1>,
    shaders: Shaders,
    shape_layout: ID3D11InputLayout,
    blends: [Option<ID3D11BlendState>; 5],
    samplers: [Option<ID3D11SamplerState>; 11],
    raster: ID3D11RasterizerState,
    /// naga's constants for vertex indices, which start at zero here.
    zeros: [Option<ID3D11Buffer>; 1],
    /// One set for every frame that is drawn at the same time.
    tables: Vec<Tables>,
    surfaces: Vec<Pooled>,
    images: HashMap<usize, (Weak<ImageData>, ID3D11ShaderResourceView)>,
    captures: Vec<Captured>,
    /// Reusable scheduling and pool-tracking scratch buffers.
    turns: TurnList,
    surface_offsets: Vec<usize>,
    last_turn: Vec<usize>,
    places: Vec<Option<usize>>,
    needed: Vec<(usize, SurfaceId)>,
    below: Option<BelowPicture>,
    /// What the shader that reads light needs to know: its quad and its target.
    light: [Table; 2],
}

/// The last picture of a [`Below`], kept so that it is read once however much glass there is.
struct BelowPicture {
    of: Weak<dyn Below>,
    count: u32,
    is: D3D11_TEXTURE2D_DESC,
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    target: ID3D11RenderTargetView,
}

/// The data of a frame.
#[derive(Default)]
struct Tables {
    slots: Table,
    slot_views: Vec<ID3D11ShaderResourceView>,
    clips: Table,
    elements: Table,
    shapes: Option<(ID3D11Buffer, usize)>,
    idle: u32,
}

impl Tables {
    fn fill(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        window: &D3D11RenderPassContext,
        frame: &Frame,
    ) -> Result<()> {
        let needed = size_of::<Slot>() * frame.slots.len();
        if self.slots.reserve(device, needed)? {
            self.slot_views.clear();
        }
        let buffer = self.slots.buffer.as_ref().context("the slots were reserved")?;
        while self.slot_views.len() < frame.slots.len() {
            let first = self.slot_views.len() * SLOT_WORDS;
            self.slot_views.push(raw_view(device, buffer, first, SLOT_WORDS)?);
        }
        let target = [0.0, 0.0, window.size.width.0 as f32, window.size.height.0 as f32];
        fill(
            context,
            buffer,
            &[(0, bytes(&frame.slots)), (frame.surfaces[WINDOW].target as usize * size_of::<Slot>(), bytes(&target))],
        )?;
        self.clips.fill(device, context, bytes(&frame.clips))?;
        self.elements.fill(device, context, bytes(&frame.elements))?;

        let data = bytes(&frame.shapes);
        if !data.is_empty() {
            if !self.shapes.as_ref().is_some_and(|(_, size)| *size >= data.len()) {
                let size = data.len().max(16 * 1024).next_power_of_two();
                self.shapes = Some((dynamic_buffer(device, size, D3D11_BIND_VERTEX_BUFFER, false)?, size));
            }
            if let Some((buffer, _)) = &self.shapes {
                fill(context, buffer, &[(0, data)])?;
            }
        }
        Ok(())
    }
}

/// A buffer the shaders read as raw words. It grows and is filled anew for every frame.
#[derive(Default)]
struct Table {
    buffer: Option<ID3D11Buffer>,
    view: Option<ID3D11ShaderResourceView>,
    bytes: usize,
}

struct Pooled {
    format: Format,
    size: [u32; 2],
    levels: u32,
    bytes: usize,
    texture: ID3D11Texture2D,
    all: ID3D11ShaderResourceView,
    /// Only for colours and fields.
    target: Option<ID3D11RenderTargetView>,
    /// Only for chains, one per level.
    level_views: Vec<ID3D11ShaderResourceView>,
    level_writes: Vec<ID3D11UnorderedAccessView>,
    used: bool,
    /// Frames since it was last needed.
    idle: u32,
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

fn blend_index(blend: Blend) -> usize {
    match blend {
        Blend::Replace => 0,
        Blend::Under => 1,
        Blend::Mode(CompositingMode::SourceOver) => 2,
        Blend::Mode(CompositingMode::DestinationOut) => 3,
        Blend::Mode(CompositingMode::DestinationIn) => 4,
    }
}

fn bytes<T: Copy>(values: &[T]) -> &[u8] {
    // SAFETY: only called with `repr(C)` structs of 32-bit numbers, which have no padding.
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), std::mem::size_of_val(values)) }
}

/// Unwraps what a `Create...` call hands back through a pointer.
fn made<T>(value: Option<T>) -> Result<T> {
    value.context("Direct3D returned nothing")
}

fn dynamic_buffer(device: &ID3D11Device, size: usize, bind: D3D11_BIND_FLAG, raw: bool) -> Result<ID3D11Buffer> {
    let description = D3D11_BUFFER_DESC {
        ByteWidth: size as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: bind.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: if raw { D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS.0 as u32 } else { 0 },
        StructureByteStride: 0,
    };
    let mut buffer = None;
    // SAFETY: the description lives through the call.
    unsafe { device.CreateBuffer(&description, None, Some(&mut buffer))? };
    made(buffer)
}

fn raw_view(
    device: &ID3D11Device,
    buffer: &ID3D11Buffer,
    first: usize,
    words: usize,
) -> Result<ID3D11ShaderResourceView> {
    let description = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D11_SRV_DIMENSION_BUFFEREX,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            BufferEx: D3D11_BUFFEREX_SRV {
                FirstElement: first as u32,
                NumElements: words as u32,
                Flags: D3D11_BUFFEREX_SRV_FLAG_RAW.0 as u32,
            },
        },
    };
    let mut view = None;
    // SAFETY: the description lives through the call.
    unsafe { device.CreateShaderResourceView(buffer, Some(&description), Some(&mut view))? };
    made(view)
}

fn fill(context: &ID3D11DeviceContext, buffer: &ID3D11Buffer, parts: &[(usize, &[u8])]) -> Result<()> {
    // SAFETY: the callers made the buffer at least as large as the parts, and nothing else maps it.
    unsafe {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
        for (offset, data) in parts {
            std::ptr::copy_nonoverlapping(data.as_ptr(), mapped.pData.cast::<u8>().add(*offset), data.len());
        }
        context.Unmap(buffer, 0);
    }
    Ok(())
}

impl Table {
    /// Makes room for `needed` bytes. Returns whether the buffer is a new one.
    fn reserve(&mut self, device: &ID3D11Device, needed: usize) -> Result<bool> {
        if self.buffer.is_some() && self.bytes >= needed {
            return Ok(false);
        }
        let size = needed.max(64 * size_of::<Slot>()).next_power_of_two();
        let buffer = dynamic_buffer(device, size, D3D11_BIND_SHADER_RESOURCE, true)?;
        self.view = Some(raw_view(device, &buffer, 0, size / 4)?);
        self.buffer = Some(buffer);
        self.bytes = size;
        Ok(true)
    }

    fn fill(&mut self, device: &ID3D11Device, context: &ID3D11DeviceContext, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        self.reserve(device, data.len())?;
        fill(context, self.buffer.as_ref().context("the table was reserved")?, &[(0, data)])
    }
}

fn blend_state(device: &ID3D11Device, blend: Blend) -> Result<ID3D11BlendState> {
    let mut target = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: true.into(),
        SrcBlend: D3D11_BLEND_ONE,
        DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: D3D11_BLEND_ONE,
        DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    match blend {
        Blend::Replace => target.BlendEnable = false.into(),
        Blend::Under => {
            target.SrcBlend = D3D11_BLEND_INV_DEST_ALPHA;
            target.SrcBlendAlpha = D3D11_BLEND_INV_DEST_ALPHA;
            target.DestBlend = D3D11_BLEND_ONE;
            target.DestBlendAlpha = D3D11_BLEND_ONE;
        }
        Blend::Mode(CompositingMode::SourceOver) => {}
        Blend::Mode(CompositingMode::DestinationOut) => {
            target.SrcBlend = D3D11_BLEND_ZERO;
            target.SrcBlendAlpha = D3D11_BLEND_ZERO;
        }
        Blend::Mode(CompositingMode::DestinationIn) => {
            target.SrcBlend = D3D11_BLEND_ZERO;
            target.SrcBlendAlpha = D3D11_BLEND_ZERO;
            target.DestBlend = D3D11_BLEND_SRC_ALPHA;
            target.DestBlendAlpha = D3D11_BLEND_SRC_ALPHA;
        }
    }
    let mut description = D3D11_BLEND_DESC::default();
    description.RenderTarget[0] = target;
    let mut state = None;
    // SAFETY: the description lives through the call.
    unsafe { device.CreateBlendState(&description, Some(&mut state))? };
    made(state)
}

impl Pooled {
    fn new(device: &ID3D11Device, surface: &Surface) -> Result<Self> {
        let Surface { format, size, levels, .. } = *surface;
        let pixels = match format {
            Format::Color => DXGI_FORMAT_B8G8R8A8_UNORM,
            Format::Chain => DXGI_FORMAT_R8G8B8A8_UNORM,
            Format::Field => DXGI_FORMAT_R16G16B16A16_FLOAT,
        };
        let writes = if format == Format::Chain { D3D11_BIND_UNORDERED_ACCESS } else { D3D11_BIND_RENDER_TARGET };
        let description = D3D11_TEXTURE2D_DESC {
            Width: size[0],
            Height: size[1],
            MipLevels: levels,
            ArraySize: 1,
            Format: pixels,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | writes.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let (mut texture, mut all, mut target) = (None, None, None);
        let mut level_views = Vec::new();
        let mut level_writes = Vec::new();
        // SAFETY: every description lives through its call.
        unsafe {
            device
                .CreateTexture2D(&description, None, Some(&mut texture))
                .with_context(|| format!("a {format:?} surface of {size:?}"))?;
            let texture: ID3D11Texture2D = made(texture)?;
            device.CreateShaderResourceView(&texture, None, Some(&mut all))?;
            if format == Format::Chain {
                for level in 0..levels {
                    let read = D3D11_SHADER_RESOURCE_VIEW_DESC {
                        Format: pixels,
                        ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
                        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                            Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: level, MipLevels: 1 },
                        },
                    };
                    let write = D3D11_UNORDERED_ACCESS_VIEW_DESC {
                        Format: pixels,
                        ViewDimension: D3D11_UAV_DIMENSION_TEXTURE2D,
                        Anonymous: D3D11_UNORDERED_ACCESS_VIEW_DESC_0 {
                            Texture2D: D3D11_TEX2D_UAV { MipSlice: level },
                        },
                    };
                    let (mut view, mut access) = (None, None);
                    device.CreateShaderResourceView(&texture, Some(&read), Some(&mut view))?;
                    device.CreateUnorderedAccessView(&texture, Some(&write), Some(&mut access))?;
                    level_views.push(made(view)?);
                    level_writes.push(made(access)?);
                }
            } else {
                device.CreateRenderTargetView(&texture, None, Some(&mut target))?;
            }
            Ok(Self {
                format,
                size,
                levels,
                bytes: surface_bytes(format, size, levels),
                texture,
                all: made(all)?,
                target,
                level_views,
                level_writes,
                used: false,
                idle: 0,
            })
        }
    }
}

impl Backend {
    fn new(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<Self> {
        let (mut layout, mut sampler, mut raster, mut zeros) = (None, None, None, None);
        let attributes: [D3D11_INPUT_ELEMENT_DESC; 12] = std::array::from_fn(|index| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: s!("LOC"),
            SemanticIndex: index as u32,
            Format: if index == 10 { DXGI_FORMAT_R32G32B32A32_UINT } else { DXGI_FORMAT_R32G32B32A32_FLOAT },
            InputSlot: 0,
            AlignedByteOffset: 16 * index as u32,
            InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
            InstanceDataStepRate: 1,
        });
        // SAFETY: every description lives through its call.
        unsafe {
            device.CreateInputLayout(&attributes, shaders::SHAPE_VS.dxbc, Some(&mut layout))?;
            let clamped = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: D3D11_FLOAT32_MAX,
                ..Default::default()
            };
            device.CreateSamplerState(&clamped, Some(&mut sampler))?;
            let solid = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                ScissorEnable: true.into(),
                ..Default::default()
            };
            device.CreateRasterizerState(&solid, Some(&mut raster))?;
            let data = [0u32; 4];
            let constants = D3D11_BUFFER_DESC {
                ByteWidth: 16,
                Usage: D3D11_USAGE_IMMUTABLE,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            let initial = D3D11_SUBRESOURCE_DATA { pSysMem: data.as_ptr().cast(), ..Default::default() };
            device.CreateBuffer(&constants, Some(&initial), Some(&mut zeros))?;
        }
        let sampler = made(sampler)?;
        let samplers = std::array::from_fn(|_| Some(sampler.clone()));
        let zeros = [Some(made(zeros)?)];
        let context1 = context.cast().ok();
        Ok(Self {
            device: device.clone(),
            context: context.clone(),
            context1,
            shaders: Shaders::default(),
            shape_layout: made(layout)?,
            blends: Default::default(),
            samplers,
            raster: made(raster)?,
            zeros,
            tables: Vec::new(),
            surfaces: Vec::new(),
            images: HashMap::new(),
            captures: Vec::new(),
            turns: TurnList::default(),
            surface_offsets: Vec::new(),
            last_turn: Vec::new(),
            places: Vec::new(),
            needed: Vec::new(),
            below: None,
            light: Default::default(),
        })
    }

    fn run(&mut self, window: &D3D11RenderPassContext, frames: &[(&Frame, Area)]) -> Result<()> {
        if self.tables.len() < frames.len() {
            self.tables.resize_with(frames.len(), Tables::default);
        }
        for ((frame, _), tables) in frames.iter().zip(&mut self.tables) {
            tables.fill(&self.device, &self.context, window, frame)?;
            tables.idle = 0;
        }
        let is_below = |command: &Command| matches!(command, Command::Below { .. });
        let looks = frames.iter().find(|(frame, _)| frame.below.is_some() && frame.commands.iter().any(is_below));
        if let Some(below) = looks.and_then(|(frame, _)| frame.below.as_ref()) {
            // Without it glass sees nothing there, as it did before.
            if self.look_below(below).is_err() {
                self.below = None;
            }
        }
        self.turns.build(frames.len(), |i| frames[i].0);
        let has_blur = self.turns.ranges.iter().any(|(kind, _)| *kind == Kind::Blur);
        // SAFETY: plain state changes with objects that outlive them.
        unsafe {
            self.context.PSSetSamplers(0, Some(&self.samplers));
            self.context.VSSetConstantBuffers(0, Some(&self.zeros));
            self.context.PSSetConstantBuffers(0, Some(&self.zeros));
            if has_blur {
                self.context.CSSetSamplers(0, Some(&self.samplers));
                self.context.CSSetConstantBuffers(0, Some(&self.zeros));
            }
            self.context.RSSetState(&self.raster);
            self.context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            self.context.OMSetDepthStencilState(None, 0);
        }

        self.surface_offsets.clear();
        let mut total_surfaces = 0usize;
        for (frame, _) in frames {
            self.surface_offsets.push(total_surfaces);
            total_surfaces += frame.surfaces.len();
        }
        self.last_turn.clear();
        self.last_turn.resize(total_surfaces, 0);
        self.places.clear();
        self.places.resize(total_surfaces, None);

        let of = |step: &Step| &frames[step.frame].0.commands[step.command];
        let turns = std::mem::take(&mut self.turns);
        for (index, (_, range)) in turns.ranges.iter().enumerate() {
            for step in &turns.steps[range.clone()] {
                let base = self.surface_offsets[step.frame];
                of(step).each_surface(|surface| self.last_turn[base + surface] = index);
            }
        }
        let mut pass = Pass {
            window,
            frames,
            frame: None,
            bound: None,
            blend: None,
            vs: None,
            ps: None,
            cs: None,
            shape_layout_bound: None,
            vb_frame: None,
        };
        let result = (|| -> Result<()> {
            for (index, (kind, range)) in turns.ranges.iter().enumerate() {
                let steps = &turns.steps[range.clone()];
                self.needed.clear();
                for step in steps {
                    of(step).each_surface(|surface| self.needed.push((step.frame, surface)));
                }
                for i in 0..self.needed.len() {
                    let (frame, surface) = self.needed[i];
                    let slot = self.surface_offsets[frame] + surface;
                    if self.places[slot].is_none() {
                        self.places[slot] = Some(self.take(&frames[frame].0.surfaces[surface])?);
                    }
                }
                if *kind == Kind::Blur {
                    self.chains(&mut pass, steps)?;
                } else {
                    for step in steps {
                        self.command(&mut pass, step.frame, of(step))?;
                    }
                }
                for i in 0..self.needed.len() {
                    let (frame, surface) = self.needed[i];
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
        self.tidy();
        result
    }

    /// Finds a free surface or makes one.
    fn take(&mut self, wanted: &Surface) -> Result<usize> {
        let found = self.surfaces.iter().position(|pooled| {
            !pooled.used
                && pooled.format == wanted.format
                && pooled.size == wanted.size
                && pooled.levels == wanted.levels
        });
        let index = match found {
            Some(index) => index,
            None => {
                self.surfaces.push(Pooled::new(&self.device, wanted)?);
                self.surfaces.len() - 1
            }
        };
        self.surfaces[index].used = true;
        self.surfaces[index].idle = 0;
        Ok(index)
    }

    /// Lets go of what has not been needed for a while, and caps idle pooled VRAM.
    fn tidy(&mut self) {
        const KEPT_FRAMES: u32 = 240;
        const MAX_POOL_BYTES: usize = 64 * 1024 * 1024;
        for surface in &mut self.surfaces {
            surface.used = false;
            surface.idle += 1;
        }
        self.surfaces.retain(|surface| surface.idle <= KEPT_FRAMES);
        let mut total_bytes: usize = self.surfaces.iter().map(|surface| surface.bytes).sum();
        while total_bytes > MAX_POOL_BYTES {
            let Some((index, _)) = self
                .surfaces
                .iter()
                .enumerate()
                .filter(|(_, surface)| surface.idle > 1)
                .max_by_key(|(_, surface)| (surface.idle, surface.bytes))
            else {
                break;
            };
            total_bytes -= self.surfaces.swap_remove(index).bytes;
        }
        for tables in &mut self.tables {
            tables.idle += 1;
        }
        while self.tables.len() > 4 && self.tables.last().is_some_and(|tables| tables.idle > KEPT_FRAMES) {
            self.tables.pop();
        }
        self.images.retain(|_, (image, _)| image.strong_count() > 0);
        self.captures.retain(|captured| captured.capture.strong_count() > 0);
    }

    fn command(&mut self, pass: &mut Pass, frame: usize, command: &Command) -> Result<()> {
        match command {
            Command::Clear(surface) => {
                let pooled = self.pooled(frame, *surface)?;
                let target = pooled.target.as_ref().context("a chain is never cleared")?;
                // SAFETY: the view belongs to this device.
                unsafe { self.context.ClearRenderTargetView(target, &[0.0; 4]) };
            }
            Command::Copy { from, to } => {
                let place =
                    self.places[self.surface_offsets[frame] + *to].context("the window can't be read directly")?;
                let to = &self.surfaces[place];
                self.copy(pass, *from, to)?;
            }
            Command::Below { to, place } => self.under(pass, frame, *to, *place)?,
            Command::Shapes { target, first, count, texture, blend, is_inside, .. } => {
                self.bind_target(pass, frame, *target)?;
                let view = match texture {
                    Texture::None => None,
                    Texture::Atlas(id) => pass.window.atlas_texture(*id),
                    Texture::Image(image) => Some(self.image(image)?),
                    Texture::Capture(capture) => Some(self.captured(capture, capture.size.get())?.picture_view.clone()),
                };
                self.bind_blend(pass, *blend)?;
                let program = if *is_inside { &shaders::SHAPE_INSIDE_PS } else { &shaders::SHAPE_PS };
                let vs_key = shaders::SHAPE_VS.name.as_ptr() as usize;
                let ps_key = program.name.as_ptr() as usize;
                let (vertex, pixel) = self.shaders.vertex_and_pixel(&self.device, &shaders::SHAPE_VS, program)?;
                // SAFETY: the instances lie inside of the buffer filled for this frame.
                unsafe {
                    if pass.shape_layout_bound != Some(true) {
                        self.context.IASetInputLayout(&self.shape_layout);
                        pass.shape_layout_bound = Some(true);
                    }
                    if pass.vb_frame != Some(frame) {
                        let buffer = self.tables[frame].shapes.as_ref().map(|(buffer, _)| buffer.clone());
                        let stride = size_of::<crate::frame::ShapeInstance>() as u32;
                        self.context.IASetVertexBuffers(0, 1, Some(&buffer), Some(&stride), Some(&0));
                        pass.vb_frame = Some(frame);
                    }
                    if pass.vs != Some(vs_key) {
                        self.context.VSSetShader(vertex, None);
                        pass.vs = Some(vs_key);
                    }
                    if pass.ps != Some(ps_key) {
                        self.context.PSSetShader(pixel, None);
                        pass.ps = Some(ps_key);
                    }
                    self.context.PSSetShaderResources(0, Some(&[view]));
                    self.context.DrawInstanced(4, *count, 0, *first);
                }
            }
            Command::Quad(quad) => self.quad(pass, frame, quad)?,
            Command::Dust { target, picture, place, count, blend, .. } => {
                self.bind_target(pass, frame, *target)?;
                self.bind_blend(pass, *blend)?;
                let view = self.captured(picture, picture.size.get())?.picture_view.clone();
                let slot = Some(self.tables[frame].slot_views[*place as usize].clone());
                let (vertex, pixel) =
                    self.shaders.vertex_and_pixel(&self.device, &shaders::DUST_VS, &shaders::DUST_PS)?;
                // SAFETY: plain state changes with objects that outlive them. The grains need no buffer.
                unsafe {
                    self.context.IASetInputLayout(None);
                    self.context.VSSetShader(vertex, None);
                    self.context.PSSetShader(pixel, None);
                    self.context.VSSetShaderResources(3, Some(std::slice::from_ref(&slot)));
                    self.context.PSSetShaderResources(0, Some(&[Some(view)]));
                    self.context.PSSetShaderResources(3, Some(&[slot]));
                    self.context.DrawInstanced(4, *count, 0, 0);
                }
                pass.shape_layout_bound = Some(false);
                (pass.vs, pass.ps) = (None, None);
            }
            Command::Chain { .. } => anyhow::bail!("chains are filled together"),
        }
        Ok(())
    }

    /// Fills chains, every level of all of them at the same time.
    fn chains(&mut self, pass: &mut Pass, steps: &[Step]) -> Result<()> {
        let first_key = shaders::CHAIN_MIRROR_CS.name.as_ptr() as usize;
        let next_key = shaders::CHAIN_DOWNSAMPLE_CS.name.as_ptr() as usize;
        let _ = self.shaders.compute(&self.device, &shaders::CHAIN_MIRROR_CS)?;
        let _ = self.shaders.compute(&self.device, &shaders::CHAIN_DOWNSAMPLE_CS)?;
        pass.bound = None;
        // SAFETY: unbinds the surfaces that are read next.
        unsafe { self.context.OMSetRenderTargets(None, None) };
        for level in 0.. {
            let mut any = false;
            let (cs_key, shader) = if level == 0 {
                (first_key, &self.shaders.compute[&first_key])
            } else {
                (next_key, &self.shaders.compute[&next_key])
            };
            for step in steps {
                let Command::Chain { source, output, mirror, size, levels } =
                    &pass.frames[step.frame].0.commands[step.command]
                else {
                    continue;
                };
                let output = self.pooled(step.frame, *output)?;
                let (read, register, slot, size) = match level {
                    0 => (&self.pooled(step.frame, *source)?.all, 4, *mirror, *size),
                    _ => match levels.get(level - 1) {
                        Some((slot, size)) => (&output.level_views[level - 1], 5, *slot, *size),
                        None => continue,
                    },
                };
                if !any && pass.cs != Some(cs_key) {
                    // SAFETY: the shader belongs to this device.
                    unsafe { self.context.CSSetShader(shader, None) };
                    pass.cs = Some(cs_key);
                }
                any = true;
                // SAFETY: the level that is written is bound before the one that is read, so no level is
                // ever bound as both.
                unsafe {
                    let write = Some(output.level_writes[level].clone());
                    self.context.CSSetUnorderedAccessViews(1, 1, Some(&write), None);
                    self.context.CSSetShaderResources(0, Some(&[Some(read.clone())]));
                    let slot = Some(self.tables[step.frame].slot_views[slot as usize].clone());
                    self.context.CSSetShaderResources(register, Some(&[slot]));
                    self.context.Dispatch(size[0].div_ceil(16), size[1].div_ceil(16), 1);
                }
            }
            if !any {
                break;
            }
        }
        // SAFETY: the chains are read by pixel shaders from here on.
        unsafe {
            self.context.CSSetUnorderedAccessViews(1, 1, Some(&None), None);
            self.context.CSSetShaderResources(0, Some(&[None]));
        }
        Ok(())
    }

    fn pooled(&self, frame: usize, surface: SurfaceId) -> Result<&Pooled> {
        let place = self.places[self.surface_offsets[frame] + surface].context("the window can't be read directly")?;
        Ok(&self.surfaces[place])
    }

    fn copy(&self, pass: &Pass, from: Area, to: &Pooled) -> Result<()> {
        let size = pass.window.size;
        let whole = Area { left: 0, top: 0, right: size.width.0, bottom: size.height.0 };
        let held = from.intersection(whole);
        if held != from
            && let Some(target) = &to.target
        {
            // The window became smaller after the frame was made.
            // SAFETY: the view belongs to this device.
            unsafe { self.context.ClearRenderTargetView(target, &[0.0; 4]) };
        }
        if held.is_empty() {
            return Ok(());
        }
        let source = D3D11_BOX {
            left: held.left as u32,
            top: held.top as u32,
            front: 0,
            right: held.right as u32,
            bottom: held.bottom as u32,
            back: 1,
        };
        let (x, y) = ((held.left - from.left) as u32, (held.top - from.top) as u32);
        // SAFETY: the box lies inside of the window and the surface is at least as large.
        unsafe {
            self.context.CopySubresourceRegion(&to.texture, 0, x, y, 0, &pass.window.render_target, 0, Some(&source));
        }
        Ok(())
    }

    fn quad(&mut self, pass: &mut Pass, frame: usize, quad: &Quad) -> Result<()> {
        self.bind_target(pass, frame, quad.target)?;
        self.bind_blend(pass, quad.blend)?;
        let vs_key = shaders::SURFACE_VS.name.as_ptr() as usize;
        let ps_key = quad.program.name.as_ptr() as usize;
        let (vertex, pixel) = self.shaders.vertex_and_pixel(&self.device, &shaders::SURFACE_VS, quad.program)?;
        let slot_views = &self.tables[frame].slot_views;
        // SAFETY: the target was bound first, so what is read is not bound for writing any more.
        unsafe {
            if pass.shape_layout_bound != Some(false) {
                self.context.IASetInputLayout(None);
                pass.shape_layout_bound = Some(false);
            }
            if pass.vs != Some(vs_key) {
                self.context.VSSetShader(vertex, None);
                pass.vs = Some(vs_key);
            }
            if pass.ps != Some(ps_key) {
                self.context.PSSetShader(pixel, None);
                pass.ps = Some(ps_key);
            }
            self.context.VSSetShaderResources(3, Some(&[Some(slot_views[quad.place as usize].clone())]));
            // All at once, so that nothing of an earlier quad stays where this one has nothing. A buffer in the
            // place of a texture crashes the driver Windows has for computers without a graphics card.
            let mut views: [Option<ID3D11ShaderResourceView>; QUAD_REGISTERS] = Default::default();
            for (register, surface) in quad.textures.iter() {
                views[*register as usize] = Some(self.pooled(frame, *surface)?.all.clone());
            }
            for (register, slot) in quad.slots.iter() {
                views[*register as usize] = Some(slot_views[*slot as usize].clone());
            }
            self.context.PSSetShaderResources(0, Some(&views));
            self.context.Draw(4, 0);
        }
        Ok(())
    }

    fn under(&mut self, pass: &mut Pass, frame: usize, to: SurfaceId, place: u32) -> Result<()> {
        let Some(view) = self.below.as_ref().map(|below| below.view.clone()) else { return Ok(()) };
        self.bind_target(pass, frame, to)?;
        self.bind_blend(pass, Blend::Under)?;
        let slot = Some(self.tables[frame].slot_views[place as usize].clone());
        let (vertex, pixel) = self.shaders.vertex_and_pixel(&self.device, &shaders::SURFACE_VS, &shaders::BELOW_PS)?;
        // SAFETY: plain state changes with objects that outlive them.
        unsafe {
            self.context.IASetInputLayout(None);
            self.context.VSSetShader(vertex, None);
            self.context.PSSetShader(pixel, None);
            self.context.VSSetShaderResources(3, Some(std::slice::from_ref(&slot)));
            self.context.PSSetShaderResources(0, Some(&[Some(view)]));
            self.context.PSSetShaderResources(3, Some(&[slot]));
            self.context.Draw(4, 0);
        }
        pass.shape_layout_bound = Some(false);
        (pass.vs, pass.ps) = (None, None);
        Ok(())
    }

    /// Learns what is below the window now. Has to come before anything else of a frame is bound.
    fn look_below(&mut self, below: &Rc<dyn Below>) -> Result<()> {
        let Some((count, light)) = below.newest(&self.device) else {
            self.below = None;
            return Ok(());
        };
        let known = self.below.take().filter(|known| std::ptr::addr_eq(known.of.as_ptr(), Rc::as_ptr(below)));
        if known.as_ref().is_some_and(|known| known.count == count) {
            self.below = known;
            return Ok(());
        }
        let mut result = Ok(known);
        let was_read = below.read(&mut |picture| {
            let known = std::mem::replace(&mut result, Ok(None)).ok().flatten();
            result = self.keep_below(below, count, light, picture, known).map(Some);
        });
        self.below = result?;
        if !was_read && let Some(below) = &mut self.below {
            // Tried again with the next frame.
            below.count = below.count.wrapping_sub(1);
        }
        Ok(())
    }

    fn keep_below(
        &mut self,
        below: &Rc<dyn Below>,
        count: u32,
        light: Light,
        picture: &ID3D11Texture2D,
        known: Option<BelowPicture>,
    ) -> Result<BelowPicture> {
        let mut is = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: every description lives through its call, and the picture can be read for as long as this runs.
        unsafe {
            picture.GetDesc(&mut is);
            let format = if light == Light::Screen { is.Format } else { DXGI_FORMAT_B8G8R8A8_UNORM };
            let same = |known: &BelowPicture| {
                (known.is.Width, known.is.Height, known.is.Format) == (is.Width, is.Height, format)
            };
            let own = match known.filter(same) {
                Some(known) => BelowPicture { count, ..known },
                None => {
                    let is = D3D11_TEXTURE2D_DESC {
                        Format: format,
                        MipLevels: 1,
                        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                        MiscFlags: 0,
                        ..is
                    };
                    let (mut texture, mut view, mut target) = (None, None, None);
                    self.device.CreateTexture2D(&is, None, Some(&mut texture))?;
                    let texture: ID3D11Texture2D = made(texture)?;
                    self.device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
                    self.device.CreateRenderTargetView(&texture, None, Some(&mut target))?;
                    BelowPicture {
                        of: Rc::downgrade(below),
                        count,
                        is,
                        texture,
                        view: made(view)?,
                        target: made(target)?,
                    }
                }
            };
            let (white, is_pq) = match light {
                Light::Screen => {
                    self.context.CopyResource(&own.texture, picture);
                    return Ok(own);
                }
                Light::Pq { white } => (white, 1.0),
                Light::Linear { white } => (white, 0.0),
            };
            let mut view = None;
            self.device.CreateShaderResourceView(picture, None, Some(&mut view))?;
            let (width, height) = (is.Width as f32, is.Height as f32);
            // `Surface` of the shader, up to its colour.
            let mut quad = [0f32; SLOT_WORDS];
            quad[2..4].copy_from_slice(&[width, height]);
            quad[16..18].copy_from_slice(&[white, is_pq]);
            let mut target = [0f32; SLOT_WORDS];
            target[2..4].copy_from_slice(&[width, height]);
            self.light[0].fill(&self.device, &self.context, bytes(&quad))?;
            self.light[1].fill(&self.device, &self.context, bytes(&target))?;
            let (quad, bound) = (self.light[0].view.clone(), self.light[1].view.clone());
            let blend = blend_state(&self.device, Blend::Replace)?;
            let (vertex, pixel) =
                self.shaders.vertex_and_pixel(&self.device, &shaders::SURFACE_VS, &shaders::BELOW_LIGHT_PS)?;
            let context = &self.context;
            context.RSSetState(&self.raster);
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: width,
                Height: height,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            context.RSSetScissorRects(Some(&[RECT {
                left: 0,
                top: 0,
                right: is.Width as i32,
                bottom: is.Height as i32,
            }]));
            context.OMSetDepthStencilState(None, 0);
            context.OMSetBlendState(&blend, None, u32::MAX);
            context.OMSetRenderTargets(Some(&[Some(own.target.clone())]), None);
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            context.IASetInputLayout(None);
            context.VSSetConstantBuffers(0, Some(&self.zeros));
            context.VSSetShader(vertex, None);
            context.PSSetShader(pixel, None);
            context.VSSetShaderResources(3, Some(std::slice::from_ref(&quad)));
            context.VSSetShaderResources(20, Some(std::slice::from_ref(&bound)));
            context.PSSetShaderResources(0, Some(&[view]));
            context.PSSetShaderResources(3, Some(&[quad]));
            context.PSSetShaderResources(20, Some(&[bound]));
            context.Draw(4, 0);
            context.OMSetRenderTargets(None, None);
            context.PSSetShaderResources(0, Some(&[None]));
            Ok(own)
        }
    }

    /// Binds a surface of a frame to draw into, and the tables that belong to the frame.
    fn bind_target(&self, pass: &mut Pass, frame: usize, target: SurfaceId) -> Result<()> {
        if pass.bound == Some((frame, target)) {
            return Ok(());
        }
        pass.bound = Some((frame, target));
        let (drawn, visible) = pass.frames[frame];
        let surface = &drawn.surfaces[target];
        let tables = &self.tables[frame];
        if pass.frame.replace(frame) != Some(frame) {
            let views = [tables.clips.view.clone(), tables.elements.view.clone()];
            // SAFETY: the views belong to this device.
            unsafe { self.context.PSSetShaderResources(21, Some(&views)) };
        }
        let (view, [width, height], seen) = if target == WINDOW {
            let size = pass.window.size;
            (pass.window.render_target_view.clone(), [size.width.0 as u32, size.height.0 as u32], visible)
        } else {
            let [width, height] = surface.size;
            let whole = Area { left: 0, top: 0, right: width as i32, bottom: height as i32 };
            let view = self.pooled(frame, target)?.target.clone().context("chains are written by compute")?;
            (view, [width, height], whole)
        };
        let viewport =
            D3D11_VIEWPORT { Width: width as f32, Height: height as f32, MaxDepth: 1.0, ..Default::default() };
        let scissor = RECT { left: seen.left, top: seen.top, right: seen.right, bottom: seen.bottom };
        let bound = [Some(tables.slot_views[surface.target as usize].clone())];
        // SAFETY: plain state changes with objects that outlive them.
        unsafe {
            self.context.OMSetRenderTargets(Some(&[Some(view)]), None);
            self.context.RSSetViewports(Some(&[viewport]));
            self.context.RSSetScissorRects(Some(&[scissor]));
            self.context.VSSetShaderResources(20, Some(&bound));
            self.context.PSSetShaderResources(20, Some(&bound));
        }
        Ok(())
    }

    fn bind_blend(&mut self, pass: &mut Pass, blend: Blend) -> Result<()> {
        if pass.blend == Some(blend) {
            return Ok(());
        }
        let index = blend_index(blend);
        let state = match &mut self.blends[index] {
            Some(state) => state,
            slot @ None => slot.insert(blend_state(&self.device, blend)?),
        };
        // SAFETY: the state belongs to this device.
        unsafe { self.context.OMSetBlendState(&*state, None, u32::MAX) };
        pass.blend = Some(blend);
        Ok(())
    }

    fn captured(&mut self, capture: &Rc<Capture>, size: [u32; 2]) -> Result<&Captured> {
        let known = self.captures.iter().position(|known| std::ptr::eq(known.capture.as_ptr(), Rc::as_ptr(capture)));
        if let Some(index) = known.filter(|&index| self.captures[index].size == size) {
            return Ok(&self.captures[index]);
        }
        let picture_desc = D3D11_TEXTURE2D_DESC {
            Width: size[0],
            Height: size[1],
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let behind_desc = D3D11_TEXTURE2D_DESC { BindFlags: 0, ..picture_desc };
        let (mut picture, mut picture_view, mut behind) = (None, None, None);
        // SAFETY: every description lives through its call.
        unsafe {
            self.device.CreateTexture2D(&picture_desc, None, Some(&mut picture))?;
            let picture: ID3D11Texture2D = made(picture)?;
            self.device.CreateShaderResourceView(&picture, None, Some(&mut picture_view))?;
            self.device.CreateTexture2D(&behind_desc, None, Some(&mut behind))?;
            let made = Captured {
                capture: Rc::downgrade(capture),
                picture,
                picture_view: made(picture_view)?,
                behind: made(behind)?,
                size,
            };
            let index = known.unwrap_or(self.captures.len());
            match known {
                Some(index) => self.captures[index] = made,
                None => self.captures.push(made),
            }
            Ok(&self.captures[index])
        }
    }

    fn image(&mut self, image: &Rc<ImageData>) -> Result<ID3D11ShaderResourceView> {
        let key = Rc::as_ptr(image) as usize;
        if let Some((known, view)) = self.images.get(&key)
            && known.strong_count() > 0
            && std::ptr::eq(known.as_ptr(), Rc::as_ptr(image))
        {
            return Ok(view.clone());
        }
        let (width, height) = (image.width, image.height);
        let pixels = image.pixels();
        anyhow::ensure!(
            pixels.len() == 4 * width as usize * height as usize && width > 0 && height > 0,
            "an image of {width}x{height} has {} bytes",
            pixels.len()
        );
        let description = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: pixels.as_ptr().cast(),
            SysMemPitch: 4 * width,
            SysMemSlicePitch: 0,
        };
        let (mut texture, mut view) = (None, None);
        // SAFETY: the pixels were counted above and outlive the call.
        unsafe {
            self.device.CreateTexture2D(&description, Some(&data), Some(&mut texture))?;
            self.device.CreateShaderResourceView(&made(texture)?, None, Some(&mut view))?;
        }
        let view: ID3D11ShaderResourceView = made(view)?;
        self.images.insert(key, (Rc::downgrade(image), view.clone()));
        Ok(view)
    }
}

/// The frames being drawn and what is bound.
struct Pass<'a> {
    window: &'a D3D11RenderPassContext,
    frames: &'a [(&'a Frame, Area)],
    /// The frame whose tables are bound.
    frame: Option<usize>,
    bound: Option<(usize, SurfaceId)>,
    blend: Option<Blend>,
    vs: Option<usize>,
    ps: Option<usize>,
    cs: Option<usize>,
    shape_layout_bound: Option<bool>,
    vb_frame: Option<usize>,
}
