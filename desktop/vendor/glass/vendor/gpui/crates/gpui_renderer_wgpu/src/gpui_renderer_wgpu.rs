#![doc = include_str!("../README.md")]

mod cosmic_text_system;
#[cfg(not(target_family = "wasm"))]
mod gpu_clock;
mod wgpu_atlas;
mod wgpu_context;
mod wgpu_renderer;

pub use cosmic_text_system::*;
pub use wgpu;
pub use wgpu_atlas::*;
pub use wgpu_context::*;
#[cfg(all(not(target_family = "wasm"), any(test, feature = "headless-renderer")))]
pub use wgpu_renderer::WgpuHeadlessRenderer;
#[cfg(not(target_family = "wasm"))]
pub use wgpu_renderer::{run_idle_reclaim_hook, set_idle_reclaim_hook};
pub use wgpu_renderer::{GpuContext, WgpuRenderPassContext, WgpuRenderer, WgpuSurfaceConfig};
