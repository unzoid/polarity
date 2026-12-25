use std::{
    any::{Any, TypeId},
    cell::{RefCell, RefMut},
    collections::HashMap,
    ops::Range,
    rc::Rc,
    slice,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, Result};
use gpui::{
    AtlasTextureId, Bounds, DevicePixels, GpuSpecs, MonochromeSprite, PaintRenderPass,
    PaintSurface, PaintedPath, PathCurve, PathPaint, PathTile, PlatformAtlas, PolychromeSprite,
    PrimitiveBatch, Quad, ScaledPixels, Scene, Shadow, Size, SubpixelSprite, Underline,
    WindowBackgroundAppearance, quad_depth, quad_depth_scale,
};
use gpui_util::ResultExt;
#[cfg(any(test, feature = "headless-renderer"))]
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_USAGE_STAGING,
};
#[cfg(debug_assertions)]
use windows::Win32::Graphics::Direct3D11::{D3D11_RLDO_DETAIL, ID3D11Debug};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
            Direct3D11::{
                D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_DEPTH_STENCIL, D3D11_BIND_RENDER_TARGET,
                D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA,
                D3D11_BLEND_INV_SRC1_COLOR, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD,
                D3D11_BLEND_SRC_ALPHA, D3D11_BLEND_SRC1_COLOR, D3D11_BLEND_ZERO, D3D11_BUFFER_DESC,
                D3D11_CLEAR_DEPTH, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COLOR_WRITE_ENABLE_ALPHA,
                D3D11_COMPARISON_ALWAYS, D3D11_COMPARISON_GREATER, D3D11_CPU_ACCESS_WRITE,
                D3D11_CULL_NONE, D3D11_DEFAULT_STENCIL_READ_MASK, D3D11_DEFAULT_STENCIL_WRITE_MASK,
                D3D11_DEPTH_STENCIL_DESC, D3D11_DEPTH_STENCILOP_DESC, D3D11_DEPTH_WRITE_MASK,
                D3D11_DEPTH_WRITE_MASK_ALL, D3D11_DEPTH_WRITE_MASK_ZERO,
                D3D11_FEATURE_D3D11_OPTIONS, D3D11_FEATURE_DATA_D3D11_OPTIONS, D3D11_FILL_SOLID,
                D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_FLOAT32_MAX, D3D11_MAP_WRITE_DISCARD,
                D3D11_RASTERIZER_DESC, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, D3D11_SAMPLER_DESC,
                D3D11_STENCIL_OP_KEEP, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC,
                D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT, ID3D11BlendState,
                ID3D11Buffer, ID3D11DepthStencilState, ID3D11DepthStencilView, ID3D11Device,
                ID3D11DeviceContext, ID3D11DeviceContext1, ID3D11PixelShader,
                ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11SamplerState,
                ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
                ID3DUserDefinedAnnotation,
            },
            DirectComposition::{
                DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget,
                IDCompositionVisual,
            },
            Dxgi::{
                Common::{
                    DXGI_ALPHA_MODE_IGNORE, DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT,
                    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_D32_FLOAT, DXGI_SAMPLE_DESC,
                },
                DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_PRESENT, DXGI_SCALING_NONE, DXGI_SCALING_STRETCH,
                DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter1, IDXGIDevice, IDXGIFactory6,
                IDXGISwapChain1,
            },
        },
    },
    core::{HSTRING, Interface},
};

use crate::FontRenderingParams;
use crate::directx_atlas::DirectXAtlas;
use crate::directx_devices::{DirectXDevices, try_to_recover_from_device_lost};
use crate::gpu_clock::GpuClock;
use crate::directx_renderer::shader_resources::{ShaderModule, ShaderStage, shader_bytes};

const RENDER_TARGET_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
const MAX_INSTANCE_BUFFER_SIZE: usize = 256 * 1024 * 1024;
const BUFFER_SHRINK_IDLE_FRAMES: u32 = 240;
const BATCH_PARAMS_SLOT_BYTES: usize = 256;
const BATCH_PARAMS_SLOT_CONSTANTS: u32 = 16;
const BATCH_PARAMS_RING_SLOTS: usize = 256;

/// Immutable shaders and state objects cached once per `ID3D11Device` / session.
#[derive(Clone)]
pub(crate) struct SharedDirectXResources {
    shadow_vs: ID3D11VertexShader,
    shadow_ps: ID3D11PixelShader,
    quad_vs: ID3D11VertexShader,
    quad_ps: ID3D11PixelShader,
    opaque_quad_vs: ID3D11VertexShader,
    opaque_quad_ps: ID3D11PixelShader,
    path_tile_vs: ID3D11VertexShader,
    path_tile_ps: ID3D11PixelShader,
    underline_vs: ID3D11VertexShader,
    underline_ps: ID3D11PixelShader,
    mono_sprite_vs: ID3D11VertexShader,
    mono_sprite_ps: ID3D11PixelShader,
    subpixel_sprite_vs: ID3D11VertexShader,
    subpixel_sprite_ps: ID3D11PixelShader,
    poly_sprite_vs: ID3D11VertexShader,
    poly_sprite_ps: ID3D11PixelShader,
    alpha_blend: ID3D11BlendState,
    opaque_blend: ID3D11BlendState,
    subpixel_blend: ID3D11BlendState,
    depth_read_only: ID3D11DepthStencilState,
    depth_write_all: ID3D11DepthStencilState,
    rasterizer: ID3D11RasterizerState,
    sampler: Option<ID3D11SamplerState>,
}

pub(crate) type SharedResourcesSlot = Arc<Mutex<Option<SharedDirectXResources>>>;

impl SharedDirectXResources {
    fn new(device: &ID3D11Device) -> Result<Self> {
        let sampler = unsafe {
            let desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MipLODBias: 0.0,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D11_COMPARISON_ALWAYS,
                BorderColor: [0.0; 4],
                MinLOD: 0.0,
                MaxLOD: D3D11_FLOAT32_MAX,
            };
            let mut output = None;
            device.CreateSamplerState(&desc, Some(&mut output))?;
            output
        };
        Ok(Self {
            shadow_vs: create_vertex_shader(
                device,
                shader_bytes(ShaderModule::Shadow, ShaderStage::Vertex)?,
            )?,
            shadow_ps: create_fragment_shader(
                device,
                shader_bytes(ShaderModule::Shadow, ShaderStage::Fragment)?,
            )?,
            quad_vs: create_vertex_shader(
                device,
                shader_bytes(ShaderModule::Quad, ShaderStage::Vertex)?,
            )?,
            quad_ps: create_fragment_shader(
                device,
                shader_bytes(ShaderModule::Quad, ShaderStage::Fragment)?,
            )?,
            opaque_quad_vs: create_vertex_shader(
                device,
                shader_bytes(ShaderModule::OpaqueQuad, ShaderStage::Vertex)?,
            )?,
            opaque_quad_ps: create_fragment_shader(
                device,
                shader_bytes(ShaderModule::OpaqueQuad, ShaderStage::Fragment)?,
            )?,
            path_tile_vs: create_vertex_shader(
                device,
                shader_bytes(ShaderModule::PathTile, ShaderStage::Vertex)?,
            )?,
            path_tile_ps: create_fragment_shader(
                device,
                shader_bytes(ShaderModule::PathTile, ShaderStage::Fragment)?,
            )?,
            underline_vs: create_vertex_shader(
                device,
                shader_bytes(ShaderModule::Underline, ShaderStage::Vertex)?,
            )?,
            underline_ps: create_fragment_shader(
                device,
                shader_bytes(ShaderModule::Underline, ShaderStage::Fragment)?,
            )?,
            mono_sprite_vs: create_vertex_shader(
                device,
                shader_bytes(ShaderModule::MonochromeSprite, ShaderStage::Vertex)?,
            )?,
            mono_sprite_ps: create_fragment_shader(
                device,
                shader_bytes(ShaderModule::MonochromeSprite, ShaderStage::Fragment)?,
            )?,
            subpixel_sprite_vs: create_vertex_shader(
                device,
                shader_bytes(ShaderModule::SubpixelSprite, ShaderStage::Vertex)?,
            )?,
            subpixel_sprite_ps: create_fragment_shader(
                device,
                shader_bytes(ShaderModule::SubpixelSprite, ShaderStage::Fragment)?,
            )?,
            poly_sprite_vs: create_vertex_shader(
                device,
                shader_bytes(ShaderModule::PolychromeSprite, ShaderStage::Vertex)?,
            )?,
            poly_sprite_ps: create_fragment_shader(
                device,
                shader_bytes(ShaderModule::PolychromeSprite, ShaderStage::Fragment)?,
            )?,
            alpha_blend: create_blend_state(device)?,
            opaque_blend: create_opaque_blend_state(device)?,
            subpixel_blend: create_blend_state_for_subpixel_rendering(device)?,
            depth_read_only: create_depth_stencil_state(device, D3D11_DEPTH_WRITE_MASK_ZERO)?,
            depth_write_all: create_depth_stencil_state(device, D3D11_DEPTH_WRITE_MASK_ALL)?,
            rasterizer: create_rasterizer_state(device)?,
            sampler,
        })
    }

    fn get_or_init(device: &ID3D11Device, slot: &SharedResourcesSlot) -> Result<Self> {
        let mut guard = slot
            .lock()
            .map_err(|_| anyhow::anyhow!("shared D3D11 resources mutex poisoned"))?;
        if let Some(shared) = guard.as_ref() {
            return Ok(shared.clone());
        }
        let shared = Self::new(device)?;
        *guard = Some(shared.clone());
        Ok(shared)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ActivePipeline {
    Shadow,
    Quad,
    OpaqueQuad,
    PathTile,
    Underline,
    MonoSprite,
    SubpixelSprite,
    PolySprite,
}

#[derive(Default)]
struct DrawStateCache {
    pipeline: Option<ActivePipeline>,
    depth_range: Option<(u32, u32)>,
    batch_start: Option<u32>,
    sprite_texture: Option<AtlasTextureId>,
}

impl DrawStateCache {
    fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Where a renderer's frames go.
#[derive(Clone, Copy)]
enum RenderTargetKind {
    /// A swap chain presented to a window, through DirectComposition unless
    /// `disable_direct_composition` is set.
    Window {
        hwnd: HWND,
        disable_direct_composition: bool,
    },
    /// A texture that is read back or discarded, never presented.
    #[cfg(any(test, feature = "headless-renderer"))]
    Offscreen,
}

impl RenderTargetKind {
    fn uses_direct_composition(&self) -> bool {
        matches!(
            self,
            RenderTargetKind::Window {
                disable_direct_composition: false,
                ..
            }
        )
    }
}

/// Renders GPUI scenes into a window using Direct3D 11.
pub struct D3D11Renderer {
    target: RenderTargetKind,
    atlas: Rc<DirectXAtlas>,
    resources: Option<DirectXResources>,
    globals: Option<DirectXGlobalElements>,
    pipelines: Option<DirectXRenderPipelines>,
    batch_params: BatchParamsBuffer,
    direct_composition: Option<DirectComposition>,
    font_rendering_params: FontRenderingParams,
    invalidate_devices: Arc<AtomicBool>,

    width: u32,
    height: u32,

    /// Whether we want to skip drwaing due to device lost events.
    ///
    /// In that case we want to discard the first frame that we draw as we got reset in the middle of a frame
    /// meaning we lost all the allocated gpu textures and scene resources.
    skip_draws: bool,
    pass_resources: PassResources,

    // Reused per-frame CPU staging buffers.
    path_paints_staging: Vec<PathPaint>,
    path_curves_staging: Vec<PathCurve>,
    path_tiles_staging: Vec<PathTile>,
    opaque_segments_staging: Vec<Range<usize>>,
    draw_state: DrawStateCache,
    clock: GpuClock,

    /// Declared last because dropping it flushes the context, which has to happen
    /// after the fields above release their resources.
    devices: Option<DirectXRendererDevices>,
}

type PassResources = Rc<RefCell<HashMap<TypeId, Box<dyn Any>>>>;

/// What a [`gpui::RenderPass`] draws with in a window rendered by Direct3D 11.
///
/// The pass may leave the device context in any state. The renderer sets its own
/// again afterwards.
pub struct D3D11RenderPassContext {
    /// The device the window is drawn with. It changes when a lost device is replaced.
    pub device: ID3D11Device,
    /// The immediate context of `device`.
    pub device_context: ID3D11DeviceContext,
    /// The frame drawn so far, with premultiplied alpha. It can't be bound as a
    /// shader resource, so a pass that reads it copies from it.
    pub render_target: ID3D11Texture2D,
    /// Draws into `render_target`.
    pub render_target_view: ID3D11RenderTargetView,
    /// The size of `render_target`.
    pub size: Size<DevicePixels>,
    /// The area the pass was painted with, after clipping.
    pub bounds: Bounds<ScaledPixels>,
    /// How GPUI draws its own text.
    pub font_rendering_params: FontRenderingParams,
    atlas: Rc<DirectXAtlas>,
    pass_resources: PassResources,
}

impl D3D11RenderPassContext {
    /// Cache one resource set per pass type and renderer. These resources are
    /// released before device replacement or shutdown. Do not retain frame targets.
    pub fn resources<T: 'static>(
        &self,
        create: impl FnOnce() -> Result<T>,
    ) -> Result<RefMut<'_, T>> {
        let mut resources = self.pass_resources.try_borrow_mut()?;
        let key = TypeId::of::<T>();
        if let std::collections::hash_map::Entry::Vacant(slot) = resources.entry(key) {
            slot.insert(Box::new(create()?));
        }
        Ok(RefMut::map(resources, |entries| {
            entries.get_mut(&key).unwrap().downcast_mut::<T>().unwrap()
        }))
    }

    /// The texture that holds the glyphs or images of `id`, or `None` once all of
    /// them were removed.
    pub fn atlas_texture(&self, id: AtlasTextureId) -> Option<ID3D11ShaderResourceView> {
        let [view] = self.atlas.get_texture_view(id)?;
        view
    }
}

/// Direct3D objects
pub(crate) struct DirectXRendererDevices {
    pub(crate) adapter: IDXGIAdapter1,
    pub(crate) dxgi_factory: IDXGIFactory6,
    pub(crate) device: ID3D11Device,
    pub(crate) device_context: ID3D11DeviceContext,
    device_context1: Option<ID3D11DeviceContext1>,
    supports_cb_offsetting: bool,
    dxgi_device: Option<IDXGIDevice>,
    annotation: Option<ID3DUserDefinedAnnotation>,
}

struct DirectXResources {
    // Direct3D rendering objects
    /// `None` for offscreen renderers, which draw into a plain texture.
    swap_chain: Option<IDXGISwapChain1>,
    render_target: Option<ID3D11Texture2D>,
    render_target_view: Option<ID3D11RenderTargetView>,
    depth_stencil_texture: Option<ID3D11Texture2D>,
    depth_stencil_view: Option<ID3D11DepthStencilView>,

    // Cached viewport
    viewport: D3D11_VIEWPORT,
}

struct DirectXRenderPipelines {
    shadow_pipeline: PipelineState<Shadow>,
    quad_pipeline: PipelineState<Quad>,
    opaque_quad_pipeline: OpaqueQuadPipeline,
    path_tile_pipeline: PipelineState<PathTile>,
    path_curves: StructuredBuffer<PathCurve>,
    path_paints: StructuredBuffer<PathPaint>,
    underline_pipeline: PipelineState<Underline>,
    mono_sprites: PipelineState<MonochromeSprite>,
    subpixel_sprites: PipelineState<SubpixelSprite>,
    poly_sprites: PipelineState<PolychromeSprite>,
}

struct DirectXGlobalElements {
    rasterizer: ID3D11RasterizerState,
    global_params_buffer: Option<ID3D11Buffer>,
    sampler: Option<ID3D11SamplerState>,
}

struct BatchParamsBuffer {
    buffer: Option<ID3D11Buffer>,
    use_offsetting: bool,
    staging_starts: Vec<u32>,
    chunk_base: usize,
}

impl BatchParamsBuffer {
    fn new(device: &ID3D11Device, use_offsetting: bool) -> Result<Self> {
        let buffer = if use_offsetting {
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: (BATCH_PARAMS_SLOT_BYTES * BATCH_PARAMS_RING_SLOTS) as u32,
                Usage: D3D11_USAGE_DYNAMIC,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                MiscFlags: 0,
                StructureByteStride: 0,
            };
            let mut buffer = None;
            unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }?;
            buffer
        } else {
            create_constant_buffer::<BatchParams>(device)?
        };
        Ok(Self {
            buffer,
            use_offsetting,
            staging_starts: Vec::new(),
            chunk_base: 0,
        })
    }

    fn prepare(
        &mut self,
        device_context: &ID3D11DeviceContext,
        scene: &Scene,
        opaque_segments: &[Range<usize>],
    ) -> Result<()> {
        if !self.use_offsetting {
            return Ok(());
        }
        self.staging_starts.clear();
        self.chunk_base = 0;

        let mut opaque_idx = 0;
        if let Some(segment) = opaque_segments.get(opaque_idx) {
            opaque_idx += 1;
            if !segment.is_empty() {
                self.staging_starts.push((segment.end - 1) as u32);
            }
        }
        let mut path_tile_cursor = 0;
        for batch in scene.batches() {
            match batch {
                PrimitiveBatch::Shadows(range)
                | PrimitiveBatch::Quads(range)
                | PrimitiveBatch::Underlines(range)
                | PrimitiveBatch::MonochromeSprites { range, .. }
                | PrimitiveBatch::SubpixelSprites { range, .. }
                | PrimitiveBatch::PolychromeSprites { range, .. } => {
                    if !range.is_empty() {
                        self.staging_starts.push(range.start as u32);
                    }
                }
                PrimitiveBatch::Paths(range) => {
                    let tiles_start = path_tile_cursor;
                    path_tile_cursor += scene.paths[range]
                        .iter()
                        .map(PaintedPath::tile_count)
                        .sum::<usize>();
                    if path_tile_cursor > tiles_start {
                        self.staging_starts.push(tiles_start as u32);
                    }
                }
                PrimitiveBatch::RenderPasses(_) => {
                    if let Some(segment) = opaque_segments.get(opaque_idx) {
                        opaque_idx += 1;
                        if !segment.is_empty() {
                            self.staging_starts.push((segment.end - 1) as u32);
                        }
                    }
                }
                PrimitiveBatch::Surfaces(_) | PrimitiveBatch::NativeViews(_) => {}
            }
        }

        if !self.staging_starts.is_empty() {
            self.upload_chunk(device_context, 0)?;
        }
        Ok(())
    }

    fn upload_chunk(&self, device_context: &ID3D11DeviceContext, base: usize) -> Result<()> {
        let buffer = self
            .buffer
            .as_ref()
            .context("batch params buffer missing")?;
        let end = self
            .staging_starts
            .len()
            .min(base + BATCH_PARAMS_RING_SLOTS);
        unsafe {
            let mut dest = std::mem::zeroed();
            device_context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut dest))?;
            let base_ptr = dest.pData as *mut u8;
            for (slot, &start_index) in self.staging_starts[base..end].iter().enumerate() {
                let slot_ptr = base_ptr.add(slot * BATCH_PARAMS_SLOT_BYTES) as *mut u32;
                slot_ptr.write(start_index);
            }
            device_context.Unmap(buffer, 0);
        }
        Ok(())
    }

    fn bind(
        &mut self,
        device_context: &ID3D11DeviceContext,
        device_context1: Option<&ID3D11DeviceContext1>,
        draw_idx: usize,
        first_instance: u32,
        last_batch_start: &mut Option<u32>,
    ) -> Result<()> {
        if *last_batch_start == Some(first_instance) {
            return Ok(());
        }
        if self.use_offsetting {
            let context1 = device_context1.context("ID3D11DeviceContext1 missing")?;
            if draw_idx - self.chunk_base >= BATCH_PARAMS_RING_SLOTS {
                self.chunk_base = draw_idx;
                self.upload_chunk(device_context, draw_idx)?;
            }
            debug_assert_eq!(
                self.staging_starts.get(draw_idx).copied(),
                Some(first_instance)
            );
            let first_constant =
                ((draw_idx - self.chunk_base) as u32) * BATCH_PARAMS_SLOT_CONSTANTS;
            let num_constants = BATCH_PARAMS_SLOT_CONSTANTS;
            unsafe {
                context1.VSSetConstantBuffers1(
                    1,
                    1,
                    Some(slice::from_ref(&self.buffer).as_ptr()),
                    Some(&first_constant),
                    Some(&num_constants),
                );
            }
        } else {
            update_batch_start(
                device_context,
                self.buffer
                    .as_ref()
                    .context("batch params buffer missing")?,
                first_instance,
            )?;
        }
        *last_batch_start = Some(first_instance);
        Ok(())
    }
}

struct Annotation<'a>(&'a ID3DUserDefinedAnnotation);

impl<'a> Annotation<'a> {
    fn new(annotation: &'a ID3DUserDefinedAnnotation, label: HSTRING) -> Self {
        unsafe { annotation.BeginEvent(&label) };
        Self(annotation)
    }
}

impl Drop for Annotation<'_> {
    fn drop(&mut self) {
        unsafe { self.0.EndEvent() };
    }
}

struct DirectComposition {
    comp_device: IDCompositionDevice,
    comp_target: IDCompositionTarget,
    comp_visual: IDCompositionVisual,
}

impl DirectXRendererDevices {
    pub(crate) fn new(
        directx_devices: &DirectXDevices,
        disable_direct_composition: bool,
    ) -> Result<Self> {
        let DirectXDevices {
            adapter,
            dxgi_factory,
            device,
            device_context,
        } = directx_devices;
        let dxgi_device = if disable_direct_composition {
            None
        } else {
            Some(device.cast().context("Creating DXGI device")?)
        };
        let annotation = device_context.cast().ok();
        let device_context1: Option<ID3D11DeviceContext1> = device_context.cast().ok();
        let supports_cb_offsetting = device_context1.is_some() && {
            let mut options = D3D11_FEATURE_DATA_D3D11_OPTIONS::default();
            unsafe {
                device.CheckFeatureSupport(
                    D3D11_FEATURE_D3D11_OPTIONS,
                    &mut options as *mut _ as _,
                    std::mem::size_of::<D3D11_FEATURE_DATA_D3D11_OPTIONS>() as u32,
                )
            }
            .is_ok()
                && options.ConstantBufferOffsetting.as_bool()
        };

        Ok(Self {
            adapter: adapter.clone(),
            dxgi_factory: dxgi_factory.clone(),
            device: device.clone(),
            device_context: device_context.clone(),
            device_context1,
            supports_cb_offsetting,
            dxgi_device,
            annotation,
        })
    }
}

impl Drop for DirectXRendererDevices {
    /// Lets D3D11 destroy the renderer's resources. The context keeps whatever it
    /// has bound alive, and only destroys released objects at the next flush or
    /// present, which may never come if no other window draws.
    fn drop(&mut self) {
        // SAFETY: the immediate context is still alive and each renderer binds
        // its own pipeline state before drawing on this shared context.
        unsafe {
            self.device_context.ClearState();
            self.device_context.Flush();
        }
    }
}

impl D3D11Renderer {
    pub(crate) fn new(
        hwnd: HWND,
        directx_devices: &DirectXDevices,
        shared_resources: &SharedResourcesSlot,
        disable_direct_composition: bool,
        font_rendering_params: FontRenderingParams,
        invalidate_devices: Arc<AtomicBool>,
    ) -> Result<Self> {
        if disable_direct_composition {
            log::info!("Direct Composition is disabled.");
        }
        Self::with_target(
            RenderTargetKind::Window {
                hwnd,
                disable_direct_composition,
            },
            directx_devices,
            shared_resources,
            font_rendering_params,
            invalidate_devices,
        )
    }

    /// Creates a renderer that draws into an offscreen texture instead of a window.
    #[cfg(any(test, feature = "headless-renderer"))]
    pub(crate) fn new_offscreen(
        directx_devices: &DirectXDevices,
        font_rendering_params: FontRenderingParams,
    ) -> Result<Self> {
        let shared_resources = Arc::new(Mutex::new(None));
        Self::with_target(
            RenderTargetKind::Offscreen,
            directx_devices,
            &shared_resources,
            font_rendering_params,
            Arc::new(AtomicBool::new(false)),
        )
    }

    fn with_target(
        target: RenderTargetKind,
        directx_devices: &DirectXDevices,
        shared_resources: &SharedResourcesSlot,
        font_rendering_params: FontRenderingParams,
        invalidate_devices: Arc<AtomicBool>,
    ) -> Result<Self> {
        let devices =
            DirectXRendererDevices::new(directx_devices, !target.uses_direct_composition())
                .context("Creating DirectX devices")?;
        let shared = SharedDirectXResources::get_or_init(&devices.device, shared_resources)
            .context("Creating shared DirectX resources")?;
        let atlas = Rc::new(DirectXAtlas::new(&devices.device, &devices.device_context));

        let resources =
            DirectXResources::new(&devices, 1, 1, target).context("Creating DirectX resources")?;
        let globals = DirectXGlobalElements::new(&devices.device, &shared)
            .context("Creating DirectX global elements")?;
        let pipelines = DirectXRenderPipelines::new(&devices.device, &shared)
            .context("Creating DirectX render pipelines")?;
        let batch_params = BatchParamsBuffer::new(&devices.device, devices.supports_cb_offsetting)
            .context("Creating DirectX batch params buffer")?;
        let direct_composition = create_direct_composition(&devices, &resources, target)?;

        Ok(Self {
            target,
            atlas,
            devices: Some(devices),
            resources: Some(resources),
            globals: Some(globals),
            pipelines: Some(pipelines),
            batch_params,
            direct_composition,
            font_rendering_params,
            invalidate_devices,
            width: 1,
            height: 1,
            skip_draws: false,
            pass_resources: PassResources::default(),
            path_paints_staging: Vec::new(),
            path_curves_staging: Vec::new(),
            path_tiles_staging: Vec::new(),
            opaque_segments_staging: Vec::new(),
            draw_state: DrawStateCache::default(),
            clock: GpuClock::default(),
        })
    }

    /// Returns the atlas used to store sprites for this renderer.
    pub fn sprite_atlas(&self) -> Rc<dyn PlatformAtlas> {
        self.atlas.clone()
    }

    #[cfg(feature = "bench-support")]
    pub(crate) fn device_context(&self) -> &ID3D11DeviceContext {
        &self
            .devices
            .as_ref()
            .expect("offscreen renderers keep their devices")
            .device_context
    }

    /// Submits recorded commands to the GPU without waiting for them.
    #[cfg(any(test, feature = "headless-renderer"))]
    pub(crate) fn flush(&self) {
        if let Some(devices) = &self.devices {
            unsafe { devices.device_context.Flush() };
        }
    }

    /// Fails if the device was removed, which offscreen renderers don't recover from.
    #[cfg(any(test, feature = "headless-renderer"))]
    pub(crate) fn check_device(&self) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        unsafe { devices.device.GetDeviceRemovedReason() }
            .context("DirectX device was lost during headless rendering")
    }

    #[cfg(test)]
    pub(crate) fn render_target(&self) -> Option<ID3D11Texture2D> {
        self.resources.as_ref()?.render_target.clone()
    }

    fn pre_draw(&mut self, clear_color: &[f32; 4], depth_scale: f32) -> Result<()> {
        let resources = self.resources.as_ref().expect("resources missing");
        let globals = self.globals.as_ref().expect("globals missing");
        let device_context = &self
            .devices
            .as_ref()
            .expect("devices missing")
            .device_context;
        let FontRenderingParams {
            gamma_ratios,
            grayscale_enhanced_contrast,
            subpixel_enhanced_contrast,
            is_bgr,
        } = self.font_rendering_params;
        update_buffer(
            device_context,
            globals.global_params_buffer.as_ref().unwrap(),
            &[GlobalParams {
                gamma_ratios,
                viewport_size: [resources.viewport.Width, resources.viewport.Height],
                grayscale_enhanced_contrast,
                subpixel_enhanced_contrast,
                is_bgr: is_bgr as u32,
                depth_scale,
                _pad: [0; 2],
            }],
        )?;
        unsafe {
            device_context.ClearRenderTargetView(
                resources
                    .render_target_view
                    .as_ref()
                    .context("missing render target view")?,
                clear_color,
            );
            device_context.ClearDepthStencilView(
                resources
                    .depth_stencil_view
                    .as_ref()
                    .context("missing depth stencil view")?,
                D3D11_CLEAR_DEPTH.0,
                0.0,
                0,
            );
        }
        self.bind_frame_state();
        Ok(())
    }

    /// Binds what every draw of a frame relies on besides its pipeline.
    fn bind_frame_state(&mut self) {
        self.draw_state.reset();
        let resources = self.resources.as_ref().expect("resources missing");
        let globals = self.globals.as_ref().expect("globals missing");
        let device_context = &self
            .devices
            .as_ref()
            .expect("devices missing")
            .device_context;
        unsafe {
            device_context.OMSetRenderTargets(
                Some(slice::from_ref(&resources.render_target_view)),
                resources.depth_stencil_view.as_ref(),
            );
            device_context.RSSetState(&globals.rasterizer);
            device_context.RSSetViewports(Some(slice::from_ref(&resources.viewport)));
            device_context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            device_context
                .VSSetConstantBuffers(0, Some(slice::from_ref(&globals.global_params_buffer)));
            if !self.batch_params.use_offsetting {
                device_context
                    .VSSetConstantBuffers(1, Some(slice::from_ref(&self.batch_params.buffer)));
            }
            device_context
                .PSSetConstantBuffers(0, Some(slice::from_ref(&globals.global_params_buffer)));
            device_context.PSSetSamplers(0, Some(slice::from_ref(&globals.sampler)));
        }
    }

    fn bind_path_tables(&self) {
        let device_context = &self
            .devices
            .as_ref()
            .expect("devices missing")
            .device_context;
        let pipelines = self.pipelines.as_ref().expect("pipelines missing");
        let buffers = [
            pipelines.path_curves.view.clone(),
            pipelines.path_paints.view.clone(),
        ];
        unsafe {
            // `path_tile_vertex` only reads `path_paints` (t3), not `path_curves` (t2).
            device_context.VSSetShaderResources(3, Some(&buffers[1..2]));
            device_context.PSSetShaderResources(2, Some(&buffers));
        }
    }

    fn discard_depth_buffer(&self) -> Option<()> {
        let context1 = self.devices.as_ref()?.device_context1.as_ref()?;
        let depth_stencil_view = self.resources.as_ref()?.depth_stencil_view.as_ref()?;
        unsafe { context1.DiscardView(depth_stencil_view) };
        Some(())
    }

    #[inline]
    fn present(&mut self) -> Result<()> {
        let swap_chain = self
            .resources
            .as_ref()
            .context("resources missing")?
            .swap_chain
            .as_ref()
            .context("offscreen renderers have no swap chain to present")?;
        let result = unsafe { swap_chain.Present(0, DXGI_PRESENT(0)) };
        result.ok().context("Presenting swap chain failed")
    }

    pub(crate) fn handle_device_lost(
        &mut self,
        directx_devices: &DirectXDevices,
        shared_resources: &SharedResourcesSlot,
    ) -> Result<()> {
        try_to_recover_from_device_lost(|| {
            self.handle_device_lost_impl(directx_devices, shared_resources)
                .context("D3D11Renderer handling device lost")
        })
    }

    fn handle_device_lost_impl(
        &mut self,
        directx_devices: &DirectXDevices,
        shared_resources: &SharedResourcesSlot,
    ) -> Result<()> {
        let target = self.target;

        #[cfg(debug_assertions)]
        let old_device = self.devices.as_ref().map(|devices| devices.device.clone());
        #[cfg(debug_assertions)]
        if let Some(device) = &old_device {
            report_live_objects(device)
                .context("Failed to report live objects after device lost")
                .log_err();
        }

        self.pass_resources.borrow_mut().clear();
        self.clock = GpuClock::default();
        self.resources.take();
        self.pipelines.take();
        self.globals.take();
        self.batch_params.buffer.take();
        self.direct_composition.take();
        self.devices.take();
        self.draw_state.reset();

        #[cfg(debug_assertions)]
        if let Some(device) = old_device {
            report_live_objects(&device)
                .context("Failed to report live objects after device lost")
                .log_err();
        }

        let devices =
            DirectXRendererDevices::new(directx_devices, !target.uses_direct_composition())
                .context("Recreating DirectX devices")?;
        let shared = SharedDirectXResources::get_or_init(&devices.device, shared_resources)
            .context("Recreating shared DirectX resources")?;
        let resources = DirectXResources::new(&devices, self.width, self.height, target)
            .context("Creating DirectX resources")?;
        let globals = DirectXGlobalElements::new(&devices.device, &shared)
            .context("Creating DirectXGlobalElements")?;
        let pipelines = DirectXRenderPipelines::new(&devices.device, &shared)
            .context("Creating DirectXRenderPipelines")?;
        let batch_params = BatchParamsBuffer::new(&devices.device, devices.supports_cb_offsetting)
            .context("Creating DirectX batch params buffer")?;

        let direct_composition = create_direct_composition(&devices, &resources, target)?;

        self.atlas
            .handle_device_lost(&devices.device, &devices.device_context);

        unsafe {
            devices.device_context.OMSetRenderTargets(
                Some(slice::from_ref(&resources.render_target_view)),
                resources.depth_stencil_view.as_ref(),
            );
        }
        self.devices = Some(devices);
        self.resources = Some(resources);
        self.globals = Some(globals);
        self.pipelines = Some(pipelines);
        self.batch_params = batch_params;
        self.direct_composition = direct_composition;
        self.skip_draws = true;
        Ok(())
    }

    /// Renders and presents a scene unless drawing is paused after device recovery.
    pub fn draw(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
    ) -> Result<()> {
        if self.skip_draws {
            // skip drawing this frame, we just recovered from a device lost event
            // and so likely do not have the textures anymore that are required for drawing
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        let context = devices.device_context.clone();
        let lap = self.clock.begin(&context);
        let result = self.render(scene, clear_color(background_appearance));
        if let Some(lap) = lap {
            self.clock.end(lap, &context);
        }
        result?;
        self.present()?;
        if let Some(devices) = &self.devices {
            self.clock.read(&context, &devices.adapter);
        }
        Ok(())
    }

    /// Clear the render target to `clear_color` and encode every
    /// primitive batch of `scene` into it, without presenting. Shared by
    /// [`draw`](Self::draw) (which then presents) and
    /// [`render_to_image`](Self::render_to_image) (which reads the target back
    /// instead), so the two cannot drift.
    pub(crate) fn render(&mut self, scene: &Scene, clear_color: [f32; 4]) -> Result<()> {
        let depth_scale = quad_depth_scale(scene.quads.len());
        self.pre_draw(&clear_color, depth_scale)?;
        self.upload_scene_buffers(scene)?;

        let mut opaque_segments_buf = std::mem::take(&mut self.opaque_segments_staging);
        let single_segment;
        let opaque_segments: &[Range<usize>] = if scene.render_passes.is_empty() {
            single_segment = [0..scene.quads.len()];
            &single_segment
        } else {
            fill_opaque_quad_segments(scene, &mut opaque_segments_buf);
            &opaque_segments_buf
        };

        let result = self.render_batches(scene, depth_scale, opaque_segments);
        self.opaque_segments_staging = opaque_segments_buf;
        result
    }

    fn render_batches(
        &mut self,
        scene: &Scene,
        depth_scale: f32,
        opaque_segments: &[Range<usize>],
    ) -> Result<()> {
        {
            let devices = self.devices.as_ref().context("devices missing")?;
            self.batch_params
                .prepare(&devices.device_context, scene, opaque_segments)?;
        }

        let annotation = self
            .devices
            .as_ref()
            .and_then(|devices| devices.annotation.clone())
            .filter(|annotation| unsafe { annotation.GetStatus().as_bool() });

        let mut opaque_idx = 0usize;
        let mut draw_idx = 0usize;
        if let Some(segment) = opaque_segments.get(opaque_idx) {
            opaque_idx += 1;
            let _annotation = annotation.as_ref().map(|annotation| {
                Annotation::new(
                    annotation,
                    HSTRING::from(format!("opaque quads ({})", segment.len())),
                )
            });
            if !segment.is_empty() {
                self.draw_opaque_quads(segment.clone(), draw_idx)?;
                draw_idx += 1;
            }
        }

        let mut quad_cursor: u32 = 0;
        let mut path_tile_cursor = 0;
        for batch in scene.batches() {
            let _annotation = annotation
                .as_ref()
                .map(|annotation| Annotation::new(annotation, HSTRING::from(batch.label())));

            // Quad shaders assign each quad its own depth.
            // In every other batch type, the depth is fixed to the position of the quad cursor.
            if matches!(&batch, PrimitiveBatch::Quads(_)) {
                self.set_viewport_depth_range(0.0, 1.0)?;
            } else {
                let depth = quad_depth(quad_cursor, depth_scale);
                self.set_viewport_depth_range(depth, depth)?;
            }

            match batch {
                PrimitiveBatch::Shadows(range) => {
                    if !range.is_empty() {
                        let res = self.draw_shadows(range.start, range.len(), draw_idx);
                        draw_idx += 1;
                        res
                    } else {
                        Ok(())
                    }
                }
                PrimitiveBatch::Quads(range) => {
                    quad_cursor += range.len() as u32;
                    if !range.is_empty() {
                        let res = self.draw_quads(range.start, range.len(), draw_idx);
                        draw_idx += 1;
                        res
                    } else {
                        Ok(())
                    }
                }
                PrimitiveBatch::Paths(range) => {
                    let tiles_start = path_tile_cursor;
                    path_tile_cursor += scene.paths[range]
                        .iter()
                        .map(PaintedPath::tile_count)
                        .sum::<usize>();
                    if path_tile_cursor > tiles_start {
                        let res = self.draw_paths(tiles_start..path_tile_cursor, draw_idx);
                        draw_idx += 1;
                        res
                    } else {
                        Ok(())
                    }
                }
                PrimitiveBatch::Underlines(range) => {
                    if !range.is_empty() {
                        let res = self.draw_underlines(range.start, range.len(), draw_idx);
                        draw_idx += 1;
                        res
                    } else {
                        Ok(())
                    }
                }
                PrimitiveBatch::MonochromeSprites { texture_id, range } => {
                    if !range.is_empty() {
                        let res = self.draw_monochrome_sprites(
                            texture_id,
                            range.start,
                            range.len(),
                            draw_idx,
                        );
                        draw_idx += 1;
                        res
                    } else {
                        Ok(())
                    }
                }
                PrimitiveBatch::SubpixelSprites { texture_id, range } => {
                    if !range.is_empty() {
                        let res = self.draw_subpixel_sprites(
                            texture_id,
                            range.start,
                            range.len(),
                            draw_idx,
                        );
                        draw_idx += 1;
                        res
                    } else {
                        Ok(())
                    }
                }
                PrimitiveBatch::PolychromeSprites { texture_id, range } => {
                    if !range.is_empty() {
                        let res = self.draw_polychrome_sprites(
                            texture_id,
                            range.start,
                            range.len(),
                            draw_idx,
                        );
                        draw_idx += 1;
                        res
                    } else {
                        Ok(())
                    }
                }
                PrimitiveBatch::Surfaces(range) => self.draw_surfaces(&scene.surfaces[range]),
                PrimitiveBatch::RenderPasses(range) => {
                    self.run_render_passes(&scene.render_passes[range])?;
                    if let Some(segment) = opaque_segments.get(opaque_idx) {
                        opaque_idx += 1;
                        if !segment.is_empty() {
                            let res = self.draw_opaque_quads(segment.clone(), draw_idx);
                            draw_idx += 1;
                            res
                        } else {
                            Ok(())
                        }
                    } else {
                        Ok(())
                    }
                }
                // Native views are only composited on macOS.
                PrimitiveBatch::NativeViews(_) => Ok(()),
            }
            .with_context(|| {
                format!(
                    "scene too large:\
                    {} paths, {} shadows, {} quads, {} underlines, {} mono, {} subpixel, {} poly, {} surfaces",
                    scene.paths.len(),
                    scene.shadows.len(),
                    scene.quads.len(),
                    scene.underlines.len(),
                    scene.monochrome_sprites.len(),
                    scene.subpixel_sprites.len(),
                    scene.polychrome_sprites.len(),
                    scene.surfaces.len(),
                )
            })?;
        }
        self.discard_depth_buffer();
        Ok(())
    }

    /// Render `scene` to an offscreen CPU image **without presenting** so
    /// the window need never be shown or visible (the macOS headless path
    /// goes through MetalRenderer; this is the Windows analogue). Draws into
    /// the existing render target, copies it into a `D3D11_USAGE_STAGING`
    /// texture, and reads back its BGRA pixels.
    #[cfg(feature = "test-support")]
    pub fn render_to_image(
        &mut self,
        scene: &Scene,
        background_appearance: WindowBackgroundAppearance,
    ) -> Result<gpui::BgraImage> {
        // A pending device-lost recovery (`skip_draws`) leaves the atlas holding
        // tile references from the previous device; drawing before the forced
        // re-render rebuilds them panics in `DirectXAtlasTextures::texture`.
        anyhow::ensure!(
            !self.skip_draws,
            "render_to_image unavailable while recovering from a lost device"
        );
        self.render(scene, clear_color(background_appearance))?;
        self.read_render_target(background_appearance)
    }

    /// Copies the render target into a CPU-readable texture and returns it as BGRA.
    #[cfg(any(test, feature = "headless-renderer"))]
    pub(crate) fn read_render_target(
        &self,
        background: WindowBackgroundAppearance,
    ) -> Result<gpui::BgraImage> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let device = &devices.device;
        let context = &devices.device_context;
        let resources = self.resources.as_ref().context("resources missing")?;
        let render_target = resources
            .render_target
            .as_ref()
            .context("render target missing")?;

        // A CPU-readable copy of the render target.
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { render_target.GetDesc(&mut desc) };
        let width = desc.Width;
        let height = desc.Height;
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
            MipLevels: 1,
            ArraySize: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..desc
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging))? };
        let staging = staging.context("creating staging texture")?;
        unsafe { context.CopyResource(&staging, render_target) };

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))? };
        let row_bytes = (width as usize) * 4;
        let mut pixels = vec![0u8; row_bytes * height as usize];
        // SAFETY: `Map` succeeded, so `pData` points at `RowPitch * height`
        // readable bytes for as long as the mapping is held, and `RowPitch >=
        // row_bytes` (it only ever adds trailing padding). `pixels` is sized
        // `row_bytes * height`, so every copy stays in bounds on both sides,
        // and the regions cannot overlap (`pixels` is a fresh allocation).
        unsafe {
            let src = mapped.pData as *const u8;
            for row in 0..height as usize {
                let s = src.add(row * mapped.RowPitch as usize);
                let d = pixels.as_mut_ptr().add(row * row_bytes);
                std::ptr::copy_nonoverlapping(s, d, row_bytes);
            }
            context.Unmap(&staging, 0);
        }
        if background == WindowBackgroundAppearance::Opaque {
            gpui::BgraImage::from_bgra(width, height, pixels)
        } else {
            gpui::BgraImage::from_premultiplied_bgra(width, height, pixels)
        }
    }

    fn set_viewport_depth_range(&mut self, minimum_depth: f32, maximum_depth: f32) -> Result<()> {
        let key = (minimum_depth.to_bits(), maximum_depth.to_bits());
        if self.draw_state.depth_range == Some(key) {
            return Ok(());
        }
        let devices = self.devices.as_ref().context("devices missing")?;
        let resources = self.resources.as_ref().context("resources missing")?;
        // Equal endpoints collapse every shader depth to the same value.
        let viewport = D3D11_VIEWPORT {
            MinDepth: minimum_depth,
            MaxDepth: maximum_depth,
            ..resources.viewport
        };
        unsafe {
            devices
                .device_context
                .RSSetViewports(Some(slice::from_ref(&viewport)))
        };
        self.draw_state.depth_range = Some(key);
        Ok(())
    }

    /// Hands the frame to each pass and takes the device context back afterwards.
    fn run_render_passes(&mut self, passes: &[PaintRenderPass]) -> Result<()> {
        {
            let devices = self.devices.as_ref().context("devices missing")?;
            let resources = self.resources.as_ref().context("resources missing")?;
            let drawings: Vec<&dyn gpui::RenderPass> =
                passes.iter().map(|pass| pass.pass.as_ref()).collect();
            let mut index = 0;
            while let Some(pass) = passes.get(index) {
                let mut context = D3D11RenderPassContext {
                    device: devices.device.clone(),
                    device_context: devices.device_context.clone(),
                    render_target: resources
                        .render_target
                        .clone()
                        .context("missing render target")?,
                    render_target_view: resources
                        .render_target_view
                        .clone()
                        .context("missing render target view")?,
                    size: Size {
                        width: DevicePixels(self.width as i32),
                        height: DevicePixels(self.height as i32),
                    },
                    bounds: pass.bounds.intersect(&pass.content_mask.bounds),
                    font_rendering_params: self.font_rendering_params,
                    atlas: self.atlas.clone(),
                    pass_resources: self.pass_resources.clone(),
                };
                index += 1;
                index += pass
                    .pass
                    .draw_with(&drawings[index..], &mut context)
                    .context("a render pass failed")
                    .log_err()
                    .unwrap_or(0);
            }
            unsafe { devices.device_context.ClearState() };
        }
        self.bind_frame_state();
        self.bind_path_tables();
        Ok(())
    }

    fn draw_opaque_quads(&mut self, quads: Range<usize>, draw_idx: usize) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let pipelines = self.pipelines.as_ref().context("pipelines missing")?;
        pipelines.opaque_quad_pipeline.draw(
            &devices.device_context,
            devices.device_context1.as_ref(),
            &pipelines.quad_pipeline,
            &mut self.batch_params,
            &mut self.draw_state,
            draw_idx,
            quads.start as u32..quads.end as u32,
        )
    }

    /// Resizes the render target, requesting device recovery if the resize fails.
    pub fn resize(&mut self, new_size: Size<DevicePixels>) {
        if let Err(error) = self.try_resize(new_size) {
            log::error!("Failed to resize renderer, invalidating devices: {error}");
            // The vsync thread must recreate the devices because the window lost its render target.
            self.invalidate_devices.store(true, Ordering::Release);
        }
    }

    pub(crate) fn try_resize(&mut self, new_size: Size<DevicePixels>) -> Result<()> {
        let width = new_size.width.0.max(1) as u32;
        let height = new_size.height.0.max(1) as u32;
        if self.width == width && self.height == height {
            return Ok(());
        }
        self.width = width;
        self.height = height;

        // Clear the render target and release the old depth buffer before allocating replacements.
        let devices = self.devices.as_ref().context("devices missing")?;
        unsafe { devices.device_context.OMSetRenderTargets(None, None) };
        let resources = self.resources.as_mut().context("resources missing")?;
        resources.render_target.take();
        resources.render_target_view.take();
        resources.depth_stencil_texture.take();
        resources.depth_stencil_view.take();

        // Resizing the swap chain requires a call to the underlying DXGI adapter, which can return the device removed error.
        // The app might have moved to a monitor that's attached to a different graphics device.
        // When a graphics device is removed or reset, the desktop resolution often changes, resulting in a window size change.
        // But here we just return the error, because we are handling device lost scenarios elsewhere.
        if let Some(swap_chain) = &resources.swap_chain {
            unsafe {
                swap_chain
                    .ResizeBuffers(
                        BUFFER_COUNT as u32,
                        width,
                        height,
                        RENDER_TARGET_FORMAT,
                        DXGI_SWAP_CHAIN_FLAG(0),
                    )
                    .context("Failed to resize swap chain")?;
            }
        }

        resources.recreate_resources(devices, width, height)?;

        unsafe {
            devices.device_context.OMSetRenderTargets(
                Some(slice::from_ref(&resources.render_target_view)),
                resources.depth_stencil_view.as_ref(),
            );
        }

        Ok(())
    }

    fn upload_scene_buffers(&mut self, scene: &Scene) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let pipelines = self.pipelines.as_mut().context("pipelines missing")?;

        if !scene.shadows.is_empty() {
            pipelines.shadow_pipeline.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.shadows,
            )?;
        } else {
            pipelines
                .shadow_pipeline
                .instances
                .note_empty(&devices.device)?;
        }

        if !scene.quads.is_empty() {
            pipelines.quad_pipeline.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.quads,
            )?;
        } else {
            pipelines
                .quad_pipeline
                .instances
                .note_empty(&devices.device)?;
        }

        let has_paths = !scene.paths.is_empty();
        if has_paths {
            self.path_paints_staging.clear();
            self.path_curves_staging.clear();
            self.path_tiles_staging.clear();
            for path in &scene.paths {
                path.append_to(
                    &mut self.path_paints_staging,
                    &mut self.path_curves_staging,
                    &mut self.path_tiles_staging,
                );
            }

            pipelines.path_tile_pipeline.update_buffer(
                &devices.device,
                &devices.device_context,
                &self.path_tiles_staging,
            )?;
            pipelines.path_curves.write(
                &devices.device,
                &devices.device_context,
                &self.path_curves_staging,
            )?;
            pipelines.path_paints.write(
                &devices.device,
                &devices.device_context,
                &self.path_paints_staging,
            )?;
        } else {
            pipelines
                .path_tile_pipeline
                .instances
                .note_empty(&devices.device)?;
            pipelines.path_curves.note_empty(&devices.device)?;
            pipelines.path_paints.note_empty(&devices.device)?;
        }

        if !scene.underlines.is_empty() {
            pipelines.underline_pipeline.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.underlines,
            )?;
        } else {
            pipelines
                .underline_pipeline
                .instances
                .note_empty(&devices.device)?;
        }

        if !scene.monochrome_sprites.is_empty() {
            pipelines.mono_sprites.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.monochrome_sprites,
            )?;
        } else {
            pipelines
                .mono_sprites
                .instances
                .note_empty(&devices.device)?;
        }

        if !scene.subpixel_sprites.is_empty() {
            pipelines.subpixel_sprites.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.subpixel_sprites,
            )?;
        } else {
            pipelines
                .subpixel_sprites
                .instances
                .note_empty(&devices.device)?;
        }

        if !scene.polychrome_sprites.is_empty() {
            pipelines.poly_sprites.update_buffer(
                &devices.device,
                &devices.device_context,
                &scene.polychrome_sprites,
            )?;
        } else {
            pipelines
                .poly_sprites
                .instances
                .note_empty(&devices.device)?;
        }

        if has_paths {
            self.bind_path_tables();
        }

        Ok(())
    }

    fn draw_shadows(&mut self, start: usize, len: usize, draw_idx: usize) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let pipelines = self.pipelines.as_ref().context("pipelines missing")?;
        pipelines.shadow_pipeline.draw_range(
            &devices.device_context,
            devices.device_context1.as_ref(),
            &mut self.batch_params,
            &mut self.draw_state,
            ActivePipeline::Shadow,
            draw_idx,
            start as u32,
            len as u32,
        )
    }

    fn draw_quads(&mut self, start: usize, len: usize, draw_idx: usize) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let pipelines = self.pipelines.as_ref().context("pipelines missing")?;
        pipelines.quad_pipeline.draw_range(
            &devices.device_context,
            devices.device_context1.as_ref(),
            &mut self.batch_params,
            &mut self.draw_state,
            ActivePipeline::Quad,
            draw_idx,
            start as u32,
            len as u32,
        )
    }

    fn draw_paths(&mut self, tile_range: Range<usize>, draw_idx: usize) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let pipelines = self.pipelines.as_ref().context("pipelines missing")?;
        pipelines.path_tile_pipeline.draw_range(
            &devices.device_context,
            devices.device_context1.as_ref(),
            &mut self.batch_params,
            &mut self.draw_state,
            ActivePipeline::PathTile,
            draw_idx,
            tile_range.start as u32,
            tile_range.len() as u32,
        )
    }

    fn draw_underlines(&mut self, start: usize, len: usize, draw_idx: usize) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let pipelines = self.pipelines.as_ref().context("pipelines missing")?;
        pipelines.underline_pipeline.draw_range(
            &devices.device_context,
            devices.device_context1.as_ref(),
            &mut self.batch_params,
            &mut self.draw_state,
            ActivePipeline::Underline,
            draw_idx,
            start as u32,
            len as u32,
        )
    }

    fn draw_monochrome_sprites(
        &mut self,
        texture_id: AtlasTextureId,
        start: usize,
        len: usize,
        draw_idx: usize,
    ) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let pipelines = self.pipelines.as_ref().context("pipelines missing")?;
        let Some(result) = self.atlas.with_texture_view(texture_id, |texture_view| {
            pipelines.mono_sprites.draw_range_with_texture(
                &devices.device_context,
                devices.device_context1.as_ref(),
                texture_id,
                texture_view,
                &mut self.batch_params,
                &mut self.draw_state,
                ActivePipeline::MonoSprite,
                draw_idx,
                start as u32,
                len as u32,
            )
        }) else {
            return Ok(());
        };
        result
    }

    fn draw_subpixel_sprites(
        &mut self,
        texture_id: AtlasTextureId,
        start: usize,
        len: usize,
        draw_idx: usize,
    ) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let pipelines = self.pipelines.as_ref().context("pipelines missing")?;
        let Some(result) = self.atlas.with_texture_view(texture_id, |texture_view| {
            pipelines.subpixel_sprites.draw_range_with_texture(
                &devices.device_context,
                devices.device_context1.as_ref(),
                texture_id,
                texture_view,
                &mut self.batch_params,
                &mut self.draw_state,
                ActivePipeline::SubpixelSprite,
                draw_idx,
                start as u32,
                len as u32,
            )
        }) else {
            return Ok(());
        };
        result
    }

    fn draw_polychrome_sprites(
        &mut self,
        texture_id: AtlasTextureId,
        start: usize,
        len: usize,
        draw_idx: usize,
    ) -> Result<()> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let pipelines = self.pipelines.as_ref().context("pipelines missing")?;
        let Some(result) = self.atlas.with_texture_view(texture_id, |texture_view| {
            pipelines.poly_sprites.draw_range_with_texture(
                &devices.device_context,
                devices.device_context1.as_ref(),
                texture_id,
                texture_view,
                &mut self.batch_params,
                &mut self.draw_state,
                ActivePipeline::PolySprite,
                draw_idx,
                start as u32,
                len as u32,
            )
        }) else {
            return Ok(());
        };
        result
    }

    fn draw_surfaces(&mut self, surfaces: &[PaintSurface]) -> Result<()> {
        if surfaces.is_empty() {
            return Ok(());
        }
        Ok(())
    }

    /// Returns the specifications of the GPU used by this renderer.
    pub fn gpu_specs(&self) -> Result<GpuSpecs> {
        let devices = self.devices.as_ref().context("devices missing")?;
        let desc = unsafe { devices.adapter.GetDesc1() }?;
        let is_software_emulated = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
        let device_name = String::from_utf16_lossy(&desc.Description)
            .trim_matches(char::from(0))
            .to_string();
        let driver_name = match desc.VendorId {
            0x10DE => "NVIDIA Corporation".to_string(),
            0x1002 => "AMD Corporation".to_string(),
            0x8086 => "Intel Corporation".to_string(),
            id => format!("Unknown Vendor (ID: {:#X})", id),
        };
        let driver_version = unsafe { devices.adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }
            .map(|version| {
                format!(
                    "{}.{}.{}.{}",
                    version >> 48,
                    (version >> 32) & 0xFFFF,
                    (version >> 16) & 0xFFFF,
                    version & 0xFFFF
                )
            })
            .context("Failed to get gpu driver info")
            .log_err()
            .unwrap_or("Unknown Driver".to_string());
        Ok(GpuSpecs {
            is_software_emulated,
            device_name,
            driver_name,
            driver_info: driver_version,
        })
    }

    /// Resumes drawing after the scene has been rebuilt with the recovered device.
    pub fn mark_drawable(&mut self) {
        self.skip_draws = false;
    }
}

impl DirectXResources {
    fn new(
        devices: &DirectXRendererDevices,
        width: u32,
        height: u32,
        target: RenderTargetKind,
    ) -> Result<Self> {
        let swap_chain = match target {
            RenderTargetKind::Window {
                hwnd,
                disable_direct_composition: true,
            } => Some(create_swap_chain(
                &devices.dxgi_factory,
                &devices.device,
                hwnd,
                width,
                height,
            )?),
            RenderTargetKind::Window {
                disable_direct_composition: false,
                ..
            } => Some(create_swap_chain_for_composition(
                &devices.dxgi_factory,
                &devices.device,
                width,
                height,
            )?),
            #[cfg(any(test, feature = "headless-renderer"))]
            RenderTargetKind::Offscreen => None,
        };

        let (
            render_target,
            render_target_view,
            depth_stencil_texture,
            depth_stencil_view,
            viewport,
        ) = create_resources(devices, swap_chain.as_ref(), width, height)?;

        Ok(Self {
            swap_chain,
            render_target: Some(render_target),
            render_target_view,
            depth_stencil_texture: Some(depth_stencil_texture),
            depth_stencil_view,
            viewport,
        })
    }

    #[inline]
    fn recreate_resources(
        &mut self,
        devices: &DirectXRendererDevices,
        width: u32,
        height: u32,
    ) -> Result<()> {
        let (
            render_target,
            render_target_view,
            depth_stencil_texture,
            depth_stencil_view,
            viewport,
        ) = create_resources(devices, self.swap_chain.as_ref(), width, height)?;
        self.render_target = Some(render_target);
        self.render_target_view = render_target_view;
        self.depth_stencil_texture = Some(depth_stencil_texture);
        self.depth_stencil_view = depth_stencil_view;
        self.viewport = viewport;
        Ok(())
    }
}

impl DirectXRenderPipelines {
    fn new(device: &ID3D11Device, shared: &SharedDirectXResources) -> Result<Self> {
        let shadow_pipeline = PipelineState::new(
            device,
            "shadow_pipeline",
            shared.shadow_vs.clone(),
            shared.shadow_ps.clone(),
            4,
            shared.alpha_blend.clone(),
            shared.depth_read_only.clone(),
        )?;
        let quad_pipeline = PipelineState::new(
            device,
            "quad_pipeline",
            shared.quad_vs.clone(),
            shared.quad_ps.clone(),
            64,
            shared.alpha_blend.clone(),
            shared.depth_read_only.clone(),
        )?;
        let path_tile_pipeline = PipelineState::new(
            device,
            "path_tile_pipeline",
            shared.path_tile_vs.clone(),
            shared.path_tile_ps.clone(),
            64,
            shared.alpha_blend.clone(),
            shared.depth_read_only.clone(),
        )?;
        let path_curves = StructuredBuffer::new(device, "path_curves", 256)?;
        let path_paints = StructuredBuffer::new(device, "path_paints", 64)?;
        let underline_pipeline = PipelineState::new(
            device,
            "underline_pipeline",
            shared.underline_vs.clone(),
            shared.underline_ps.clone(),
            4,
            shared.alpha_blend.clone(),
            shared.depth_read_only.clone(),
        )?;
        let mono_sprites = PipelineState::new(
            device,
            "monochrome_sprite_pipeline",
            shared.mono_sprite_vs.clone(),
            shared.mono_sprite_ps.clone(),
            512,
            shared.alpha_blend.clone(),
            shared.depth_read_only.clone(),
        )?;
        let subpixel_sprites = PipelineState::new(
            device,
            "subpixel_sprite_pipeline",
            shared.subpixel_sprite_vs.clone(),
            shared.subpixel_sprite_ps.clone(),
            512,
            shared.subpixel_blend.clone(),
            shared.depth_read_only.clone(),
        )?;
        let poly_sprites = PipelineState::new(
            device,
            "polychrome_sprite_pipeline",
            shared.poly_sprite_vs.clone(),
            shared.poly_sprite_ps.clone(),
            16,
            shared.alpha_blend.clone(),
            shared.depth_read_only.clone(),
        )?;
        let opaque_quad_pipeline = OpaqueQuadPipeline::new(shared);

        Ok(Self {
            shadow_pipeline,
            quad_pipeline,
            opaque_quad_pipeline,
            path_tile_pipeline,
            path_curves,
            path_paints,
            underline_pipeline,
            mono_sprites,
            subpixel_sprites,
            poly_sprites,
        })
    }
}

impl DirectComposition {
    fn new(dxgi_device: &IDXGIDevice, hwnd: HWND) -> Result<Self> {
        let comp_device = get_comp_device(dxgi_device)?;
        // Above child windows, so that a video in one of them is seen behind the interface.
        let comp_target = unsafe { comp_device.CreateTargetForHwnd(hwnd, true) }?;
        let comp_visual = unsafe { comp_device.CreateVisual() }?;

        Ok(Self {
            comp_device,
            comp_target,
            comp_visual,
        })
    }

    fn set_swap_chain(&self, swap_chain: &IDXGISwapChain1) -> Result<()> {
        unsafe {
            self.comp_visual.SetContent(swap_chain)?;
            self.comp_target.SetRoot(&self.comp_visual)?;
            self.comp_device.Commit()?;
        }
        Ok(())
    }
}

impl DirectXGlobalElements {
    fn new(device: &ID3D11Device, shared: &SharedDirectXResources) -> Result<Self> {
        let global_params_buffer = create_constant_buffer::<GlobalParams>(device)?;
        Ok(Self {
            rasterizer: shared.rasterizer.clone(),
            global_params_buffer,
            sampler: shared.sampler.clone(),
        })
    }
}

#[derive(Debug, Default)]
#[repr(C)]
struct GlobalParams {
    gamma_ratios: [f32; 4],
    viewport_size: [f32; 2],
    grayscale_enhanced_contrast: f32,
    subpixel_enhanced_contrast: f32,
    is_bgr: u32,
    depth_scale: f32,
    _pad: [u32; 2],
}

#[derive(Clone, Copy, Debug, Default)]
#[repr(C, align(16))]
struct BatchParams {
    start_index: u32,
    _padding: [u32; 3],
}

struct StructuredBuffer<T> {
    label: &'static str,
    buffer: ID3D11Buffer,
    capacity: usize,
    initial_capacity: usize,
    window_peak: usize,
    idle_frames: u32,
    view: Option<ID3D11ShaderResourceView>,
    _marker: std::marker::PhantomData<T>,
}

impl<T> StructuredBuffer<T> {
    fn new(device: &ID3D11Device, label: &'static str, capacity: usize) -> Result<Self> {
        let buffer = create_buffer(device, std::mem::size_of::<T>(), capacity)?;
        let view = create_buffer_view(device, &buffer)?;
        Ok(StructuredBuffer {
            label,
            buffer,
            capacity,
            initial_capacity: capacity,
            window_peak: 0,
            idle_frames: 0,
            view,
            _marker: std::marker::PhantomData,
        })
    }

    fn write(
        &mut self,
        device: &ID3D11Device,
        device_context: &ID3D11DeviceContext,
        data: &[T],
    ) -> Result<()> {
        if data.is_empty() {
            return self.note_empty(device);
        }
        self.window_peak = self.window_peak.max(data.len());
        if self.capacity < data.len() {
            self.ensure_capacity(device, data.len())?;
            self.idle_frames = 0;
            self.window_peak = data.len();
        } else {
            self.maybe_shrink(device, data.len())?;
        }
        update_buffer(device_context, &self.buffer, data)
    }

    fn note_empty(&mut self, device: &ID3D11Device) -> Result<()> {
        self.maybe_shrink(device, 0)
    }

    fn maybe_shrink(&mut self, device: &ID3D11Device, len: usize) -> Result<()> {
        if self.capacity > self.initial_capacity.saturating_mul(4) && len < self.capacity / 4 {
            self.idle_frames += 1;
            if self.idle_frames >= BUFFER_SHRINK_IDLE_FRAMES {
                let target = self
                    .window_peak
                    .saturating_mul(2)
                    .next_power_of_two()
                    .max(self.initial_capacity);
                if target < self.capacity {
                    log::debug!(
                        "Shrinking {} buffer size from {} to {}",
                        self.label,
                        self.capacity,
                        target
                    );
                    let buffer = create_buffer(device, std::mem::size_of::<T>(), target)?;
                    let view = create_buffer_view(device, &buffer)?;
                    self.buffer = buffer;
                    self.view = view;
                    self.capacity = target;
                }
                self.idle_frames = 0;
                self.window_peak = len;
            }
        } else {
            self.idle_frames = 0;
            self.window_peak = len;
        }
        Ok(())
    }

    fn ensure_capacity(&mut self, device: &ID3D11Device, len: usize) -> Result<()> {
        if self.capacity < len {
            let element_size = std::mem::size_of::<T>().max(1);
            let required_size = len.checked_mul(element_size);
            anyhow::ensure!(
                required_size.is_some_and(|size| size <= MAX_INSTANCE_BUFFER_SIZE),
                "{} buffer needs {len} elements of {element_size} bytes, above the maximum of {MAX_INSTANCE_BUFFER_SIZE} bytes",
                self.label
            );
            let new_capacity = len
                .next_power_of_two()
                .min(MAX_INSTANCE_BUFFER_SIZE / element_size);
            log::debug!(
                "Updating {} buffer size from {} to {}",
                self.label,
                self.capacity,
                new_capacity
            );
            let buffer = create_buffer(device, std::mem::size_of::<T>(), new_capacity)?;
            let view = create_buffer_view(device, &buffer)?;
            self.buffer = buffer;
            self.view = view;
            self.capacity = new_capacity;
        }
        Ok(())
    }
}

struct PipelineState<T> {
    vertex: ID3D11VertexShader,
    fragment: ID3D11PixelShader,
    instances: StructuredBuffer<T>,
    blend_state: ID3D11BlendState,
    depth_stencil_state: ID3D11DepthStencilState,
}

impl<T> PipelineState<T> {
    fn new(
        device: &ID3D11Device,
        label: &'static str,
        vertex: ID3D11VertexShader,
        fragment: ID3D11PixelShader,
        buffer_size: usize,
        blend_state: ID3D11BlendState,
        depth_stencil_state: ID3D11DepthStencilState,
    ) -> Result<Self> {
        Ok(PipelineState {
            vertex,
            fragment,
            instances: StructuredBuffer::new(device, label, buffer_size)?,
            blend_state,
            depth_stencil_state,
        })
    }

    fn update_buffer(
        &mut self,
        device: &ID3D11Device,
        device_context: &ID3D11DeviceContext,
        data: &[T],
    ) -> Result<()> {
        self.instances.write(device, device_context, data)
    }

    fn draw_range(
        &self,
        device_context: &ID3D11DeviceContext,
        device_context1: Option<&ID3D11DeviceContext1>,
        batch_params: &mut BatchParamsBuffer,
        draw_state: &mut DrawStateCache,
        pipeline: ActivePipeline,
        draw_idx: usize,
        first_instance: u32,
        instance_count: u32,
    ) -> Result<()> {
        self.ensure_range(first_instance, instance_count)?;
        batch_params.bind(
            device_context,
            device_context1,
            draw_idx,
            first_instance,
            &mut draw_state.batch_start,
        )?;
        if draw_state.pipeline != Some(pipeline) {
            set_pipeline_state(
                device_context,
                slice::from_ref(&self.instances.view),
                &self.vertex,
                &self.fragment,
                &self.blend_state,
                &self.depth_stencil_state,
            );
            draw_state.pipeline = Some(pipeline);
        }
        unsafe {
            device_context.DrawInstanced(4, instance_count, 0, 0);
        }
        Ok(())
    }

    fn draw_range_with_texture(
        &self,
        device_context: &ID3D11DeviceContext,
        device_context1: Option<&ID3D11DeviceContext1>,
        texture_id: AtlasTextureId,
        texture: &[Option<ID3D11ShaderResourceView>],
        batch_params: &mut BatchParamsBuffer,
        draw_state: &mut DrawStateCache,
        pipeline: ActivePipeline,
        draw_idx: usize,
        first_instance: u32,
        instance_count: u32,
    ) -> Result<()> {
        self.ensure_range(first_instance, instance_count)?;
        batch_params.bind(
            device_context,
            device_context1,
            draw_idx,
            first_instance,
            &mut draw_state.batch_start,
        )?;
        if draw_state.pipeline != Some(pipeline) {
            set_pipeline_state(
                device_context,
                slice::from_ref(&self.instances.view),
                &self.vertex,
                &self.fragment,
                &self.blend_state,
                &self.depth_stencil_state,
            );
            draw_state.pipeline = Some(pipeline);
        }
        unsafe {
            if draw_state.sprite_texture != Some(texture_id) {
                device_context.VSSetShaderResources(0, Some(texture));
                device_context.PSSetShaderResources(0, Some(texture));
                draw_state.sprite_texture = Some(texture_id);
            }
            device_context.DrawInstanced(4, instance_count, 0, 0);
        }
        Ok(())
    }

    fn ensure_range(&self, first_instance: u32, instance_count: u32) -> Result<()> {
        anyhow::ensure!(
            first_instance as usize + instance_count as usize <= self.instances.capacity,
            "DirectX instance range exceeds the {} buffer",
            self.instances.label
        );
        Ok(())
    }
}

/// Draws opaque rectangles ahead of everything else, writing depth so that
/// later passes skip the pixels they cover.
struct OpaqueQuadPipeline {
    vertex: ID3D11VertexShader,
    fragment: ID3D11PixelShader,
    blend_state: ID3D11BlendState,
    depth_stencil_state: ID3D11DepthStencilState,
}

impl OpaqueQuadPipeline {
    fn new(shared: &SharedDirectXResources) -> Self {
        OpaqueQuadPipeline {
            vertex: shared.opaque_quad_vs.clone(),
            fragment: shared.opaque_quad_ps.clone(),
            blend_state: shared.opaque_blend.clone(),
            depth_stencil_state: shared.depth_write_all.clone(),
        }
    }

    /// Draws the quads in `quads`, last first. The vertex shader drops all but
    /// opaque rectangles.
    fn draw(
        &self,
        device_context: &ID3D11DeviceContext,
        device_context1: Option<&ID3D11DeviceContext1>,
        quad_pipeline: &PipelineState<Quad>,
        batch_params: &mut BatchParamsBuffer,
        draw_state: &mut DrawStateCache,
        draw_idx: usize,
        quads: Range<u32>,
    ) -> Result<()> {
        if quads.is_empty() {
            return Ok(());
        }
        let quad_count = quads.end - quads.start;
        quad_pipeline.ensure_range(quads.start, quad_count)?;
        // Drawing front to back lets the depth test skip pixels that a later
        // quad already covers.
        batch_params.bind(
            device_context,
            device_context1,
            draw_idx,
            quads.end - 1,
            &mut draw_state.batch_start,
        )?;
        if draw_state.pipeline != Some(ActivePipeline::OpaqueQuad) {
            set_pipeline_state(
                device_context,
                slice::from_ref(&quad_pipeline.instances.view),
                &self.vertex,
                &self.fragment,
                &self.blend_state,
                &self.depth_stencil_state,
            );
            draw_state.pipeline = Some(ActivePipeline::OpaqueQuad);
        }
        unsafe { device_context.DrawInstanced(4, quad_count, 0, 0) };
        Ok(())
    }
}

impl Drop for D3D11Renderer {
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        if let Some(devices) = &self.devices {
            report_live_objects(&devices.device).ok();
        }
    }
}

/// Splits the scene's quads at every render pass, in drawing order.
///
/// Opaque quads are drawn ahead of the primitives beneath them. A render pass
/// may read the frame, so the quads above it have to wait until it has run.
fn fill_opaque_quad_segments(scene: &Scene, segments: &mut Vec<Range<usize>>) {
    segments.clear();
    let mut start = 0;
    let mut cursor = 0;
    for batch in scene.batches() {
        match batch {
            PrimitiveBatch::Quads(range) => cursor = range.end,
            PrimitiveBatch::RenderPasses(_) => {
                segments.push(start..cursor);
                start = cursor;
            }
            _ => {}
        }
    }
    segments.push(start..scene.quads.len());
}

/// Attaches a window's composition swap chain to the window, if it uses DirectComposition.
fn create_direct_composition(
    devices: &DirectXRendererDevices,
    resources: &DirectXResources,
    target: RenderTargetKind,
) -> Result<Option<DirectComposition>> {
    let RenderTargetKind::Window {
        hwnd,
        disable_direct_composition: false,
    } = target
    else {
        return Ok(None);
    };
    let dxgi_device = devices
        .dxgi_device
        .as_ref()
        .context("DirectComposition needs a DXGI device")?;
    let swap_chain = resources
        .swap_chain
        .as_ref()
        .context("DirectComposition needs a swap chain")?;
    let composition =
        DirectComposition::new(dxgi_device, hwnd).context("Creating DirectComposition")?;
    composition
        .set_swap_chain(swap_chain)
        .context("Setting swap chain for DirectComposition")?;
    Ok(Some(composition))
}

/// The color a window's frame starts from before the scene is drawn.
fn clear_color(background_appearance: WindowBackgroundAppearance) -> [f32; 4] {
    match background_appearance {
        WindowBackgroundAppearance::Opaque => [1.0f32; 4],
        _ => [0.0f32; 4],
    }
}

#[inline]
fn get_comp_device(dxgi_device: &IDXGIDevice) -> Result<IDCompositionDevice> {
    Ok(unsafe { DCompositionCreateDevice(dxgi_device)? })
}

fn create_swap_chain_for_composition(
    dxgi_factory: &IDXGIFactory6,
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<IDXGISwapChain1> {
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: width,
        Height: height,
        Format: RENDER_TARGET_FORMAT,
        Stereo: false.into(),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: BUFFER_COUNT as u32,
        // Composition SwapChains only support the DXGI_SCALING_STRETCH Scaling.
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
        Flags: 0,
    };
    Ok(unsafe { dxgi_factory.CreateSwapChainForComposition(device, &desc, None)? })
}

fn create_swap_chain(
    dxgi_factory: &IDXGIFactory6,
    device: &ID3D11Device,
    hwnd: HWND,
    width: u32,
    height: u32,
) -> Result<IDXGISwapChain1> {
    use windows::Win32::Graphics::Dxgi::DXGI_MWA_NO_ALT_ENTER;

    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: width,
        Height: height,
        Format: RENDER_TARGET_FORMAT,
        Stereo: false.into(),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: BUFFER_COUNT as u32,
        Scaling: DXGI_SCALING_NONE,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_IGNORE,
        Flags: 0,
    };
    let swap_chain =
        unsafe { dxgi_factory.CreateSwapChainForHwnd(device, hwnd, &desc, None, None) }?;
    unsafe { dxgi_factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER) }?;
    Ok(swap_chain)
}

#[inline]
fn create_resources(
    devices: &DirectXRendererDevices,
    swap_chain: Option<&IDXGISwapChain1>,
    width: u32,
    height: u32,
) -> Result<(
    ID3D11Texture2D,
    Option<ID3D11RenderTargetView>,
    ID3D11Texture2D,
    Option<ID3D11DepthStencilView>,
    D3D11_VIEWPORT,
)> {
    let (render_target, render_target_view) =
        create_render_target_and_its_view(swap_chain, &devices.device, width, height)?;
    let (depth_stencil_texture, depth_stencil_view) =
        create_depth_stencil_texture_and_view(&devices.device, width, height)?;
    let viewport = set_viewport(&devices.device_context, width as f32, height as f32);
    Ok((
        render_target,
        render_target_view,
        depth_stencil_texture,
        depth_stencil_view,
        viewport,
    ))
}

#[inline]
fn create_render_target_and_its_view(
    swap_chain: Option<&IDXGISwapChain1>,
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<(ID3D11Texture2D, Option<ID3D11RenderTargetView>)> {
    let render_target: ID3D11Texture2D = match swap_chain {
        Some(swap_chain) => unsafe { swap_chain.GetBuffer(0) }?,
        None => {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: RENDER_TARGET_FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut texture = None;
            unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
            texture.context("creating offscreen render target")?
        }
    };
    let mut render_target_view = None;
    unsafe { device.CreateRenderTargetView(&render_target, None, Some(&mut render_target_view))? };
    Ok((render_target, render_target_view))
}

#[inline]
fn set_viewport(device_context: &ID3D11DeviceContext, width: f32, height: f32) -> D3D11_VIEWPORT {
    let viewport = [D3D11_VIEWPORT {
        TopLeftX: 0.0,
        TopLeftY: 0.0,
        Width: width,
        Height: height,
        MinDepth: 0.0,
        MaxDepth: 1.0,
    }];
    unsafe { device_context.RSSetViewports(Some(&viewport)) };
    viewport[0]
}

#[inline]
fn create_depth_stencil_texture_and_view(
    device: &ID3D11Device,
    width: u32,
    height: u32,
) -> Result<(ID3D11Texture2D, Option<ID3D11DepthStencilView>)> {
    let texture = unsafe {
        let mut output = None;
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_D32_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_DEPTH_STENCIL.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        device.CreateTexture2D(&desc, None, Some(&mut output))?;
        output.unwrap()
    };
    let mut view = None;
    unsafe { device.CreateDepthStencilView(&texture, None, Some(&mut view))? };
    Ok((texture, view))
}

#[inline]
fn create_rasterizer_state(device: &ID3D11Device) -> Result<ID3D11RasterizerState> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        FrontCounterClockwise: false.into(),
        DepthBias: 0,
        DepthBiasClamp: 0.0,
        SlopeScaledDepthBias: 0.0,
        DepthClipEnable: true.into(),
        ScissorEnable: false.into(),
        MultisampleEnable: true.into(),
        AntialiasedLineEnable: false.into(),
    };
    let mut state = None;
    // SAFETY: the descriptor and output slot are valid for the duration of the call.
    unsafe { device.CreateRasterizerState(&desc, Some(&mut state))? };
    state.context("Creating rasterizer state returned no state")
}

// https://learn.microsoft.com/en-us/windows/win32/api/d3d11/ns-d3d11-d3d11_blend_desc
#[inline]
fn create_blend_state(device: &ID3D11Device) -> Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0].BlendEnable = true.into();
    desc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC_ALPHA;
    desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
    desc.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
    desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA;
    desc.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
    unsafe {
        let mut state = None;
        device.CreateBlendState(&desc, Some(&mut state))?;
        Ok(state.unwrap())
    }
}

#[inline]
fn create_opaque_blend_state(device: &ID3D11Device) -> Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0].BlendEnable = false.into();
    desc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].SrcBlend = D3D11_BLEND_ONE;
    desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
    desc.RenderTarget[0].DestBlend = D3D11_BLEND_ZERO;
    desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_ZERO;
    desc.RenderTarget[0].RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
    unsafe {
        let mut state = None;
        device.CreateBlendState(&desc, Some(&mut state))?;
        Ok(state.unwrap())
    }
}

#[inline]
fn create_depth_stencil_state(
    device: &ID3D11Device,
    write_mask: D3D11_DEPTH_WRITE_MASK,
) -> Result<ID3D11DepthStencilState> {
    let stencil_op = D3D11_DEPTH_STENCILOP_DESC {
        StencilFailOp: D3D11_STENCIL_OP_KEEP,
        StencilDepthFailOp: D3D11_STENCIL_OP_KEEP,
        StencilPassOp: D3D11_STENCIL_OP_KEEP,
        StencilFunc: D3D11_COMPARISON_ALWAYS,
    };
    let desc = D3D11_DEPTH_STENCIL_DESC {
        DepthEnable: true.into(),
        DepthWriteMask: write_mask,
        DepthFunc: D3D11_COMPARISON_GREATER,
        StencilEnable: false.into(),
        StencilReadMask: D3D11_DEFAULT_STENCIL_READ_MASK as u8,
        StencilWriteMask: D3D11_DEFAULT_STENCIL_WRITE_MASK as u8,
        FrontFace: stencil_op,
        BackFace: stencil_op,
    };
    unsafe {
        let mut state = None;
        device.CreateDepthStencilState(&desc, Some(&mut state))?;
        Ok(state.unwrap())
    }
}

#[inline]
fn create_blend_state_for_subpixel_rendering(device: &ID3D11Device) -> Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0].BlendEnable = true.into();
    desc.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    desc.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC1_COLOR;
    desc.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC1_COLOR;
    // It does not make sense to draw transparent subpixel-rendered text, since it cannot be meaningfully alpha-blended onto anything else.
    desc.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE;
    desc.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_ZERO;
    desc.RenderTarget[0].RenderTargetWriteMask =
        D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8 & !D3D11_COLOR_WRITE_ENABLE_ALPHA.0 as u8;

    unsafe {
        let mut state = None;
        device.CreateBlendState(&desc, Some(&mut state))?;
        Ok(state.unwrap())
    }
}

#[inline]
fn create_vertex_shader(device: &ID3D11Device, bytes: &[u8]) -> Result<ID3D11VertexShader> {
    unsafe {
        let mut shader = None;
        device.CreateVertexShader(bytes, None, Some(&mut shader))?;
        Ok(shader.unwrap())
    }
}

#[inline]
fn create_fragment_shader(device: &ID3D11Device, bytes: &[u8]) -> Result<ID3D11PixelShader> {
    unsafe {
        let mut shader = None;
        device.CreatePixelShader(bytes, None, Some(&mut shader))?;
        Ok(shader.unwrap())
    }
}

#[inline]
fn create_constant_buffer<T>(device: &ID3D11Device) -> Result<Option<ID3D11Buffer>> {
    const { assert!(std::mem::size_of::<T>() != 0 && std::mem::size_of::<T>().is_multiple_of(16)) };
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: std::mem::size_of::<T>() as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut buffer = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }?;
    Ok(buffer)
}

#[inline]
fn create_buffer(
    device: &ID3D11Device,
    element_size: usize,
    buffer_size: usize,
) -> Result<ID3D11Buffer> {
    let byte_width = element_size
        .checked_mul(buffer_size)
        .and_then(|size| u32::try_from(size).ok())
        .context("structured buffer size overflows u32")?;
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
        StructureByteStride: u32::try_from(element_size)
            .context("structured buffer stride overflows u32")?,
    };
    let mut buffer = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }?;
    Ok(buffer.unwrap())
}

#[inline]
fn create_buffer_view(
    device: &ID3D11Device,
    buffer: &ID3D11Buffer,
) -> Result<Option<ID3D11ShaderResourceView>> {
    let mut view = None;
    unsafe { device.CreateShaderResourceView(buffer, None, Some(&mut view)) }?;
    Ok(view)
}

#[inline]
fn update_buffer<T>(
    device_context: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    data: &[T],
) -> Result<()> {
    unsafe {
        let mut dest = std::mem::zeroed();
        device_context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut dest))?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), dest.pData as _, data.len());
        device_context.Unmap(buffer, 0);
    }
    Ok(())
}

#[inline]
fn update_batch_start(
    device_context: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    first_instance: u32,
) -> Result<()> {
    update_buffer(
        device_context,
        buffer,
        &[BatchParams {
            start_index: first_instance,
            _padding: [0; 3],
        }],
    )
}

#[inline]
fn set_pipeline_state(
    device_context: &ID3D11DeviceContext,
    buffer_view: &[Option<ID3D11ShaderResourceView>],
    vertex_shader: &ID3D11VertexShader,
    fragment_shader: &ID3D11PixelShader,
    blend_state: &ID3D11BlendState,
    depth_stencil_state: &ID3D11DepthStencilState,
) {
    unsafe {
        device_context.VSSetShaderResources(1, Some(buffer_view));
        device_context.PSSetShaderResources(1, Some(buffer_view));
        device_context.VSSetShader(vertex_shader, None);
        device_context.PSSetShader(fragment_shader, None);
        device_context.OMSetBlendState(blend_state, None, 0xFFFFFFFF);
        device_context.OMSetDepthStencilState(depth_stencil_state, 0);
    }
}

#[cfg(debug_assertions)]
fn report_live_objects(device: &ID3D11Device) -> Result<()> {
    let debug_device: ID3D11Debug = device.cast()?;
    unsafe {
        debug_device.ReportLiveDeviceObjects(D3D11_RLDO_DETAIL)?;
    }
    Ok(())
}

const BUFFER_COUNT: usize = 3;

pub(crate) mod shader_resources {
    use anyhow::Result;

    #[derive(Copy, Clone, Debug, Eq, PartialEq)]
    pub(crate) enum ShaderModule {
        Quad,
        OpaqueQuad,
        Shadow,
        Underline,
        PathTile,
        MonochromeSprite,
        SubpixelSprite,
        PolychromeSprite,
    }

    #[derive(Copy, Clone, Debug, Eq, PartialEq)]
    pub(crate) enum ShaderStage {
        Vertex,
        Fragment,
    }

    macro_rules! compiled_shader {
        ($name:literal) => {
            include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso"))
        };
    }

    pub(crate) fn shader_bytes(module: ShaderModule, stage: ShaderStage) -> Result<&'static [u8]> {
        let bytes: &'static [u8] = match (module, stage) {
            (ShaderModule::Quad, ShaderStage::Vertex) => compiled_shader!("quad_vs"),
            (ShaderModule::Quad, ShaderStage::Fragment) => compiled_shader!("quad_ps"),
            (ShaderModule::OpaqueQuad, ShaderStage::Vertex) => compiled_shader!("opaque_quad_vs"),
            (ShaderModule::OpaqueQuad, ShaderStage::Fragment) => compiled_shader!("opaque_quad_ps"),
            (ShaderModule::Shadow, ShaderStage::Vertex) => compiled_shader!("shadow_vs"),
            (ShaderModule::Shadow, ShaderStage::Fragment) => compiled_shader!("shadow_ps"),
            (ShaderModule::Underline, ShaderStage::Vertex) => compiled_shader!("underline_vs"),
            (ShaderModule::Underline, ShaderStage::Fragment) => compiled_shader!("underline_ps"),
            (ShaderModule::PathTile, ShaderStage::Vertex) => compiled_shader!("path_tile_vs"),
            (ShaderModule::PathTile, ShaderStage::Fragment) => compiled_shader!("path_tile_ps"),
            (ShaderModule::MonochromeSprite, ShaderStage::Vertex) => {
                compiled_shader!("monochrome_sprite_vs")
            }
            (ShaderModule::MonochromeSprite, ShaderStage::Fragment) => {
                compiled_shader!("monochrome_sprite_ps")
            }
            (ShaderModule::SubpixelSprite, ShaderStage::Vertex) => {
                compiled_shader!("subpixel_sprite_vs")
            }
            (ShaderModule::SubpixelSprite, ShaderStage::Fragment) => {
                compiled_shader!("subpixel_sprite_ps")
            }
            (ShaderModule::PolychromeSprite, ShaderStage::Vertex) => {
                compiled_shader!("polychrome_sprite_vs")
            }
            (ShaderModule::PolychromeSprite, ShaderStage::Fragment) => {
                compiled_shader!("polychrome_sprite_ps")
            }
        };
        // The build script emits empty placeholders when it cannot run fxc.exe.
        anyhow::ensure!(
            !bytes.is_empty(),
            "gpui_renderer_d3d11 was built without compiled shaders; see build.rs"
        );
        Ok(bytes)
    }
}
