//! Draws a window with wgpu, behind the interface of `gpui_renderer_metal`.

use anyhow::Result;
use gpui::{DevicePixels, Scene, Size};
use gpui_renderer_wgpu::{GpuContext, WgpuAtlas, WgpuRenderer, WgpuSurfaceConfig, wgpu};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceDisplayP3};
use objc2_quartz_core::{CAAutoresizingMask, CAMetalDrawable, CAMetalLayer};
use std::rc::Rc;

pub(crate) type Context = GpuContext;

pub(crate) struct Renderer {
    layer: Retained<CAMetalLayer>,
    renderer: WgpuRenderer,
    colors: Option<CFRetained<CGColorSpace>>,
}

pub(crate) fn new_renderer(
    context: Context,
    transparent: bool,
    use_display_p3: bool,
) -> Result<Renderer> {
    let layer = CAMetalLayer::new();
    layer.setNeedsDisplayOnBoundsChange(true);
    layer.setAutoresizingMask(
        CAAutoresizingMask::LayerWidthSizable | CAAutoresizingMask::LayerHeightSizable,
    );
    let config = WgpuSurfaceConfig {
        size: gpui::size(DevicePixels(1), DevicePixels(1)),
        transparent,
        preferred_present_mode: Some(wgpu::PresentMode::Fifo),
    };
    // SAFETY: The layer was made above, and lives as long as the renderer.
    let renderer = unsafe {
        WgpuRenderer::new_from_layer(context, Retained::as_ptr(&layer).cast_mut().cast(), config)
    }?;
    // SAFETY: The constant is extern, from Core Graphics.
    let display_p3 = || CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 }));
    let colors = if use_display_p3 { display_p3() } else { None };
    let renderer = Renderer {
        layer,
        renderer,
        colors,
    };
    renderer.restore_colors();
    Ok(renderer)
}

impl Renderer {
    pub(crate) fn layer(&self) -> Option<&CAMetalLayer> {
        Some(&self.layer)
    }

    pub(crate) fn layer_ptr(&self) -> *mut CAMetalLayer {
        Retained::as_ptr(&self.layer).cast_mut()
    }

    pub(crate) fn sprite_atlas(&self) -> &Rc<WgpuAtlas> {
        self.renderer.sprite_atlas()
    }

    pub(crate) fn gpu_specs(&self) -> gpui::GpuSpecs {
        self.renderer.gpu_specs().unwrap_or_default()
    }

    pub(crate) fn presents_with_transaction(&self) -> bool {
        self.layer.presentsWithTransaction()
    }

    /// wgpu asks the layer for it whenever it takes a drawable.
    pub(crate) fn set_presents_with_transaction(&mut self, presents_with_transaction: bool) {
        self.layer
            .setPresentsWithTransaction(presents_with_transaction);
    }

    pub(crate) fn update_drawable_size(&mut self, size: Size<DevicePixels>) {
        self.renderer.update_drawable_size(size);
        self.restore_colors();
    }

    /// wgpu forgets them whenever it configures the layer.
    fn restore_colors(&self) {
        if let Some(colors) = &self.colors {
            self.layer.setColorspace(Some(colors));
        }
    }

    pub(crate) fn update_transparency(&mut self, transparent: bool) {
        self.renderer.update_transparency(transparent);
        self.restore_colors();
    }

    pub(crate) fn destroy(&mut self) {
        self.renderer.destroy();
    }

    pub(crate) fn draw(&mut self, scene: &Scene) {
        self.renderer.draw(scene);
    }

    pub(crate) fn draw_with_drawable(
        &mut self,
        scene: &Scene,
        _: Option<Retained<ProtocolObject<dyn CAMetalDrawable>>>,
    ) {
        self.draw(scene);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn render_to_image(&mut self, _: &Scene) -> Result<gpui::BgraImage> {
        anyhow::bail!("only a headless renderer makes pictures with wgpu")
    }
}
