//! A piece of glass for other views to lie on.

use crate::control::Environment;
use crate::glass::{Appearance, GlassGroup, GlassMaterial, GlassShape, GlassVariant};
use gpui::{Bounds, IntoElement, Styled, canvas};
use std::cell::Cell;
use std::rc::Rc;
use uiui_render::geometry::{Rect, Size, size};
use uiui_render::paint;

/// Glass as large as its parent, which has to be `relative`. Goes before what lies on it.
#[derive(Clone)]
pub struct GlassPanel {
    glass: Rc<GlassGroup>,
    /// Round ends without one.
    corner_radius: Option<f64>,
    variant: GlassVariant,
    cached: Rc<Cell<Option<(Size, Appearance, f64)>>>,
}

impl GlassPanel {
    pub fn capsule() -> Self {
        Self {
            glass: Rc::new(GlassGroup::new(1.0)),
            corner_radius: None,
            variant: GlassVariant::Regular,
            cached: Rc::new(Cell::new(None)),
        }
    }

    pub fn rounded(corner_radius: f64) -> Self {
        Self { corner_radius: Some(corner_radius), ..Self::capsule() }
    }

    /// Dark enough for white on it over anything, see [`GlassVariant::Film`].
    pub fn over_film(self) -> Self {
        Self { variant: GlassVariant::Film, ..self }
    }

    /// Glass on its way in or out.
    pub fn set_opacity(&self, opacity: f64) {
        self.glass.layer().set_opacity(opacity);
    }

    pub fn element(&self) -> impl IntoElement + use<> {
        let Self { glass, corner_radius, variant, cached } = self.clone();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let environment = Environment::of(window, cx);
                let extent = size(f32::from(bounds.size.width).into(), f32::from(bounds.size.height).into());
                let (appearance, scale) = (environment.appearance, environment.display_scale);
                let key = (extent, appearance, scale);
                if cached.get() != Some(key) {
                    cached.set(Some(key));
                    glass.set_display_scale(scale);
                    glass.set_material(GlassMaterial::resolve(variant, extent, appearance, scale));
                    let whole = Rect::from_size(extent);
                    glass.set_shapes([match corner_radius {
                        Some(radius) => GlassShape::new(whole, radius),
                        None => GlassShape::capsule(whole),
                    }]);
                }
                paint(glass.layer(), bounds.origin, Bounds::new(Default::default(), window.viewport_size()), window);
            },
        )
        .absolute()
        .inset_0()
    }
}
