//! What a lens is made of on its way from a resting knob to a piece of lifted glass, from UiUi's
//! liquidLens::MaterialView.

use super::{LensStyle, RestingShadow};
use crate::control::Environment;
use crate::glass::{Appearance, GlassMaterial, GlassVariant, highlight_vibrancy};
use uiui_render::color::{Color, ColorMatrix};
use uiui_render::filter::Filter;
use uiui_render::geometry::{Rect, Size, point, rect};
use uiui_render::layer::{
    BackdropLayer, CornerCurve, Layer, PortalLayer, SdfEffect, SdfElementLayer, SdfLayer, Shadow, ShadowPlacement,
};

/// Room around the lens for refraction, light and shadow.
const MARGIN: f64 = 24.0;
/// Fainter than half a step of a colour channel.
const INVISIBLE: f64 = 1.0 / 512.0;
/// How wide the edge of a steady lens is and how far it bends. The words it rests on stay as they are.
const STEADY_BEND: (f64, f64) = (7.0, -12.0);

/// The shape of the lens for one purpose.
struct Field {
    layer: SdfLayer,
    element: SdfElementLayer,
}

impl Field {
    fn new(parent: &Layer, effect: SdfEffect, ovalization: f64) -> Self {
        let (layer, element) = (SdfLayer::new(), SdfElementLayer::new());
        layer.set_draws_in_parent(false);
        layer.set_effect(effect);
        element.set_corner_curve(CornerCurve::Continuous);
        element.set_ovalization(ovalization);
        layer.add_sublayer(&element);
        parent.add_sublayer(&layer);
        Self { layer, element }
    }

    fn set_size(&self, size: Size) {
        self.layer.set_frame(Rect::from_size(size).outset(MARGIN));
        self.element.set_frame(rect(MARGIN, MARGIN, size.width, size.height));
        self.element.set_corner_radius(size.shorter_side() / 2.0);
    }
}

fn bend(height: f64) -> SdfEffect {
    SdfEffect::Displacement { height, curvature: 1.0, angle: 0.0, mask_offset: 0.0 }
}

/// Everything the look of the lens depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Look {
    pub size: Size,
    pub lift: f64,
    pub expansion: f64,
    pub style: LensStyle,
    pub warps_below: bool,
    /// Without a fill the resting lens is made of what is behind it.
    pub fill: Option<Color>,
    pub shadow: Option<RestingShadow>,
    pub tint: Color,
    pub environment: Environment,
}

pub(super) struct Material {
    /// Shows the material in the lens's own place. An overlay takes over while the lens lifts.
    portal: PortalLayer,
    /// Keeps the material in place without drawing it.
    placement: Layer,
    wrapper: Layer,
    contour: Field,
    /// The bend shared by the content and what is below.
    warp_map: Field,
    background_warp: Option<BackdropLayer>,
    background_map: Option<Field>,
    background_warp_filters: Option<(f64, f64)>,
    fill: Layer,
    resting: Option<BackdropLayer>,
    resting_appearance: Option<Appearance>,
    glass: BackdropLayer,
    material_warp: Layer,
    material_warp_amount: f64,
    material_map: Field,
    content_warp: Layer,
    content_warp_amount: f64,
    content: PortalLayer,
    has_content: bool,
    inner_shadow: Layer,
    foreground: BackdropLayer,
    highlight: Layer,
    highlight_field: Field,
    full_cache: Option<((Size, Appearance, Color, LensStyle), GlassMaterial)>,
    look: Option<Look>,
}

impl Material {
    pub fn new(style: LensStyle) -> Self {
        let wrapper = Layer::new();
        const OVALIZATION: f64 = 0.5;
        let is_steady = style == LensStyle::Steady;
        let contour = Field::new(&wrapper, SdfEffect::Output, 0.0);
        let warp_map = Field::new(&wrapper, bend(if is_steady { STEADY_BEND.0 } else { 11.2 }), OVALIZATION);
        let (background_map, background_warp) = if is_steady {
            (None, None)
        } else {
            let map = Field::new(&wrapper, bend(36.0), OVALIZATION);
            let warp = BackdropLayer::new();
            wrapper.add_sublayer(&warp);
            (Some(map), Some(warp))
        };
        let material_map = Field::new(&wrapper, bend(0.0), 0.0);

        let fill = Layer::new();
        fill.set_corner_curve(CornerCurve::Continuous);
        wrapper.add_sublayer(&fill);
        let resting = (!is_steady).then(|| {
            let resting = BackdropLayer::new();
            resting.set_corner_curve(CornerCurve::Continuous);
            wrapper.add_sublayer(&resting);
            resting
        });
        let glass = BackdropLayer::new();
        wrapper.add_sublayer(&glass);

        let material_warp = Layer::new();
        let content_warp = Layer::new();
        let content = PortalLayer::new();
        content.set_matches_position(true);
        content.set_matches_transform(true);
        content.set_hides_source(true);
        content_warp.add_sublayer(&content);
        content_warp.set_hidden(true);
        content_warp.set_masks_to_bounds(true);
        material_warp.add_sublayer(&content_warp);
        let inner_shadow = Layer::new();
        inner_shadow.set_corner_curve(CornerCurve::Continuous);
        material_warp.add_sublayer(&inner_shadow);
        wrapper.add_sublayer(&material_warp);

        let foreground = BackdropLayer::new();
        wrapper.add_sublayer(&foreground);
        let highlight = Layer::new();
        let highlight_field = Field::new(&highlight, SdfEffect::Output, 0.0);
        highlight_field.layer.set_draws_in_parent(true);
        highlight.set_filters(vec![Filter::VibrantColorMatrix {
            matrix: highlight_vibrancy(),
            clamp_limit: 1.0,
            preserves_hue: false,
        }]);
        wrapper.add_sublayer(&highlight);

        let placement = Layer::new();
        placement.set_draws_in_parent(false);
        placement.add_sublayer(&wrapper);
        let portal = PortalLayer::new();
        portal.set_source(Some(&wrapper));
        Self {
            portal,
            placement,
            wrapper,
            contour,
            warp_map,
            background_warp,
            background_map,
            background_warp_filters: None,
            fill,
            resting,
            resting_appearance: None,
            glass,
            material_warp,
            material_warp_amount: 0.0,
            material_map,
            content_warp,
            content_warp_amount: 0.0,
            content,
            has_content: false,
            inner_shadow,
            foreground,
            highlight,
            highlight_field,
            full_cache: None,
            look: None,
        }
    }

    pub fn add_to(&self, layer: &Layer) {
        layer.add_sublayer(&self.placement);
        layer.add_sublayer(&self.portal);
    }

    pub fn layer(&self) -> &Layer {
        &self.wrapper
    }

    /// A layer whose picture the lens takes over and bends. It disappears from its own place.
    pub fn set_content(&mut self, content: Option<&Layer>) {
        self.content.set_source(content);
        self.content_warp.set_hidden(content.is_none());
        self.has_content = content.is_some();
        self.look = None;
    }

    /// Whether an overlay shows the lens instead.
    pub fn set_overlaid(&self, overlaid: bool) {
        self.portal.set_hidden(overlaid);
    }

    pub fn update(&mut self, look: Look) {
        let before = self.look.replace(look);
        if before == Some(look) {
            return;
        }
        if before.is_none_or(|before| before.size != look.size) {
            self.set_size(look.size);
        }
        self.rest(&look);
        self.lift(&look);
    }

    fn ensure_background(&mut self, size: Size) -> (&BackdropLayer, &Field) {
        if self.background_warp.is_none() || self.background_map.is_none() {
            const OVALIZATION: f64 = 0.5;
            let map = Field::new(&self.wrapper, bend(36.0), OVALIZATION);
            map.set_size(size);
            let warp = BackdropLayer::new();
            warp.set_frame(Rect::from_size(size));
            // Place before `fill` (after `contour`, `warp_map`, `material_map`).
            self.wrapper.insert_sublayer(&warp, 3);
            self.background_map = Some(map);
            self.background_warp = Some(warp);
        }
        (self.background_warp.as_ref().unwrap(), self.background_map.as_ref().unwrap())
    }

    fn set_size(&self, size: Size) {
        let frame = Rect::from_size(size);
        let radius = size.shorter_side() / 2.0;
        for layer in [&self.wrapper, &*self.portal, &*self.content, &self.fill, &self.inner_shadow, &self.highlight] {
            layer.set_frame(frame);
        }
        if let Some(background_warp) = &self.background_warp {
            background_warp.set_frame(frame);
        }
        if let Some(resting) = &self.resting {
            resting.set_frame(frame);
            resting.set_corner_radius(radius);
        }
        for layer in [&self.fill, &self.inner_shadow] {
            layer.set_corner_radius(radius);
        }
        // Larger than the lens, but still measured from its corner.
        for layer in [&self.material_warp, &self.content_warp, &*self.glass, &*self.foreground] {
            layer.set_bounds(frame.outset(MARGIN));
            layer.set_position(frame.center());
        }
        for field in [&self.contour, &self.warp_map, &self.material_map, &self.highlight_field] {
            field.set_size(size);
        }
        if let Some(background_map) = &self.background_map {
            background_map.set_size(size);
        }
    }

    /// The knob, which fades while the lens lifts.
    fn rest(&mut self, look: &Look) {
        let opacity = if 1.0 - look.lift < INVISIBLE { 0.0 } else { 1.0 - look.lift };
        let visible = opacity > 0.0;
        self.fill.set_hidden(!visible || look.fill.is_none());
        if let Some(resting) = &self.resting {
            resting.set_hidden(!visible || look.fill.is_some());
        }
        if let Some(fill) = look.fill {
            self.fill.set_background(fill.with_alpha(fill.alpha * opacity as f32));
            self.fill.set_shadow(look.shadow.map_or_else(Shadow::default, |shadow| Shadow {
                color: shadow.color,
                opacity: shadow.opacity * opacity,
                radius: shadow.radius,
                offset: shadow.offset,
                placement: ShadowPlacement::Around,
            }));
        } else if visible && let Some(resting) = &self.resting {
            resting.set_opacity(opacity);
            let appearance = look.environment.appearance;
            if self.resting_appearance != Some(appearance) {
                self.resting_appearance = Some(appearance);
                let matrix = match appearance {
                    Appearance::Light => resting_colors(1.13, -0.20),
                    Appearance::Dark => resting_colors(0.87, -0.07),
                };
                resting.set_filters(vec![Filter::Blur { radius: 2.0 }, Filter::ColorMatrix(matrix)]);
            }
        }
    }

    /// The glass, which appears while the lens lifts.
    fn lift(&mut self, look: &Look) {
        let &Look { size, lift, expansion, style, environment, .. } = look;
        let small = style == LensStyle::Small;
        let lifted = lift > 0.0;
        for layer in [&*self.glass, &*self.foreground, &self.inner_shadow] {
            layer.set_hidden(!lifted);
        }
        let faint = lift < INVISIBLE;
        self.highlight.set_hidden(faint);
        let shows_background_warp = !faint && look.warps_below;
        if let Some(background_warp) = &self.background_warp {
            background_warp.set_hidden(!shows_background_warp);
        }
        if self.has_content {
            let amount = if style == LensStyle::Steady { STEADY_BEND.1 } else { -17.5 * lift };
            if self.content_warp_amount != amount {
                self.content_warp_amount = amount;
                self.content_warp.set_filters(if amount == 0.0 {
                    Vec::new()
                } else {
                    vec![Filter::Displacement { amount, map: (*self.warp_map.layer).clone() }]
                });
            }
        }
        if !lifted {
            if self.material_warp_amount != 0.0 {
                self.material_warp_amount = 0.0;
                self.material_warp.set_filters(Vec::new());
            }
            return;
        }
        if shows_background_warp {
            let (amount, blur) = if small {
                (50.0 - 41.0 * expansion, (6.0 * (1.0 - expansion)).max(0.0))
            } else {
                (9.0 * expansion, 0.0)
            };
            let need_filters = self.background_warp_filters != Some((amount, blur));
            if need_filters {
                self.background_warp_filters = Some((amount, blur));
            }
            let (background_warp, background_map) = self.ensure_background(size);
            background_warp.set_hidden(false);
            if need_filters {
                let mut filters = Vec::with_capacity(usize::from(blur > 0.0) + 1);
                filters.push(Filter::Displacement { amount, map: (*background_map.layer).clone() });
                if blur > 0.0 {
                    filters.push(Filter::Blur { radius: blur });
                }
                background_warp.set_filters(filters);
            }
            background_warp.set_opacity(lift);
        }

        let full_key = (size, environment.appearance, look.tint, style);
        let full = match &self.full_cache {
            Some((cached_key, cached_material)) if *cached_key == full_key => *cached_material,
            _ => {
                let resolved = if small {
                    GlassMaterial::tinted_lens(size, environment.appearance, look.tint)
                } else {
                    GlassMaterial::resolve(
                        GlassVariant::Control,
                        size,
                        environment.appearance,
                        environment.display_scale,
                    )
                };
                self.full_cache = Some((full_key, resolved));
                resolved
            }
        };
        let mut material = GlassMaterial::interpolated(&GlassMaterial::identity(), &full, lift);
        let is_steady = style == LensStyle::Steady;
        if is_steady {
            // It lies in its place and does not float, so only its light and its bend show the edge.
            material.ring_opacity = 0.0;
            material.aberration_amount *= 0.4;
            // Not as far as the edge of the glass around it.
            material.inner_refraction_amount = -2.0;
        }
        let shape = self.contour.layer.clone();
        self.glass
            .set_filters(vec![Filter::GlassBackground { inputs: Box::new(material.inputs()), shape: shape.clone() }]);
        self.foreground.set_filters(vec![Filter::GlassForeground { inputs: material.foreground(), shape }]);
        self.highlight_field.layer.set_effect(SdfEffect::KeyFillHighlight(full.highlight()));
        self.highlight.set_opacity(lift);

        self.inner_shadow.set_shadow(Shadow {
            color: Color::BLACK,
            opacity: if is_steady { 0.0 } else { 0.06 * lift },
            radius: 3.0 * lift,
            offset: point(0.0, 7.0 * lift),
            placement: ShadowPlacement::Inside,
        });
        self.material_map.layer.set_effect(bend(full.content_lensing_height));
        let amount = material.content_lensing_amount;
        if self.material_warp_amount != amount {
            self.material_warp_amount = amount;
            // Without a bend the filter would only cut out the shape, which its content does already.
            self.material_warp.set_filters(if amount == 0.0 {
                Vec::new()
            } else {
                vec![Filter::Displacement { amount, map: (*self.material_map.layer).clone() }]
            });
        }
    }
}

/// Scales luminance by `gain`, saturates by a fifth and shifts by `bias`.
fn resting_colors(gain: f32, bias: f32) -> ColorMatrix {
    const CHROMA: f32 = 1.20;
    let [r, g, b] = [0.2126, 0.7152, 0.0722].map(|part: f32| (gain - CHROMA) * part);
    #[rustfmt::skip]
    let matrix = [
        CHROMA + r, g, b, 0.0, bias,
        r, CHROMA + g, b, 0.0, bias,
        r, g, CHROMA + b, 0.0, bias,
        0.0, 0.0, 0.0, 1.0, 0.0,
    ];
    ColorMatrix(matrix)
}
