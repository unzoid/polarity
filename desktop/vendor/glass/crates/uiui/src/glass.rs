//! Liquid Glass: what it is made of and the views that show it.

mod group;
mod material;

pub use group::{GlassGroup, GlassShape};
pub(crate) use material::highlight_vibrancy;
pub use material::{Appearance, CaptureScale, GlassMaterial, GlassVariant};
