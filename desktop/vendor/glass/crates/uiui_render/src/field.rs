//! Turns the shapes inside an [`SdfLayer`] into what the field shaders read. The arithmetic is that
//! of IPR's SDFField.cpp (MIT, Copyright (c) 2026 ktiays).

use crate::geometry::{Affine, Point, Rect};
use crate::layer::{CornerCurve, Layer, LayerRole, SdfEffect, SdfElementLayer, SdfLayer, SdfOperation};

/// How much further than its radius a continuous corner reaches along an edge.
pub(crate) const CORNER_REACH: f64 = 1.528665;
/// How many sigmas of a Gaussian are kept.
pub(crate) const GAUSSIAN_REACH: f64 = 2.8;
/// The largest distance a shape is drawn to.
const FARTHEST: f64 = 4096.0;

/// How much of a corner has to become circular because its edge is too short. `side` is the edge's
/// length and `radii` the sum of the radii at its two ends.
pub(crate) fn circular_blend(side: f64, radii: f64) -> f64 {
    if radii > 0.0 && side >= 0.0 {
        ((CORNER_REACH - side / radii) / (CORNER_REACH - 1.0)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Element {
    /// The element's own points to those of the field.
    pub placement: Affine,
    pub center: Point,
    /// Field points per element point.
    pub scale: f64,
    pub gradient_matrix: [f64; 4],
    /// Field points, as are the radii.
    pub half_size: [f64; 2],
    /// Bottom right, bottom left, top right, top left. Negative for continuous corners.
    pub radii: [f64; 4],
    pub per_corner: bool,
    pub blend: [f64; 2],
    pub ovalization: f64,
    pub combine: Combine,
    /// How far past its edge the element is drawn.
    pub grow: f64,
}

/// How an element meets the field drawn before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Combine {
    Write = 0,
    Union = 1,
    Subtract = 2,
}

#[derive(Clone, Debug)]
pub(crate) struct Field {
    pub elements: Vec<Element>,
    /// How far around the shapes distances are needed.
    pub outer: f64,
    pub smoothness: f64,
    pub gaussian_radius: f64,
}

impl Field {
    pub fn new(layer: &SdfLayer) -> Self {
        let base = layer.smoothness() + GAUSSIAN_REACH * layer.gaussian_radius();
        let (outer, inner) = match layer.effect() {
            SdfEffect::Output => (100.0, 10000.0),
            SdfEffect::Displacement { mask_offset, .. } => (-mask_offset, f64::INFINITY),
            SdfEffect::KeyFillHighlight(light) => (1.0, light.height * light.diffuse_height_scale.max(1.0)),
        };
        let offset = layer.effect_offset();
        let outer = base + outer + (-offset).max(0.0);
        let inner = base + inner + offset.max(0.0);

        let mut found = Vec::new();
        let mut portals = PortalSet::None;
        collect(layer, Affine::IDENTITY, &mut portals, &mut found);
        let blends = found.len() > 1;
        let grow_out = outer.clamp(1.0, FARTHEST);
        let grow_in = if layer.gaussian_radius() > 0.0 || blends { FARTHEST } else { inner };

        let mut elements: Vec<Element> = Vec::with_capacity(found.len());
        let mut domains: Vec<Rect> = if blends { Vec::with_capacity(found.len()) } else { Vec::new() };
        for (element, placement) in found {
            let bounds = element.bounds();
            let Affine { a, b, c, d, .. } = placement;
            let longest = b.hypot(d).max(a.hypot(c));
            if longest <= 0.0 || longest.is_nan() {
                continue;
            }
            let scale = placement.determinant() / longest;
            let continuous = element.corner_curve() == CornerCurve::Continuous;
            let radii = element.corner_radii();
            let radii = [radii.bottom_right, radii.bottom_left, radii.top_right, radii.top_left]
                .map(|radius| radius.max(0.01) * scale);
            let per_corner = radii.iter().any(|&radius| radius != radii[0]);
            let half_size = [bounds.size.width * 0.5 * scale, bounds.size.height * 0.5 * scale];
            let blend = if !per_corner && continuous {
                half_size.map(|half| circular_blend(2.0 * half, 2.0 * radii[0]))
            } else {
                [1.0, 1.0]
            };
            let subtracts = element.operation() == SdfOperation::Subtraction;
            let combine = if subtracts {
                Combine::Subtract
            } else if blends {
                let domain = placement.bounding_box(bounds).outset(outer);
                let hits = domains.iter().any(|earlier| earlier.meets(domain));
                domains.push(domain);
                if hits { Combine::Union } else { Combine::Write }
            } else {
                Combine::Write
            };
            elements.push(Element {
                placement,
                center: bounds.center(),
                scale,
                gradient_matrix: [d / longest, -b / longest, -c / longest, a / longest],
                half_size,
                radii: if continuous { radii.map(|radius| -radius) } else { radii },
                per_corner,
                blend,
                ovalization: element.ovalization(),
                combine,
                grow: if subtracts { grow_in.clamp(1.0, FARTHEST) } else { grow_out },
            });
            if subtracts && blends {
                domains.push(placement.bounding_box(bounds).outset(outer));
            }
        }
        Self { elements, outer, smoothness: layer.smoothness(), gaussian_radius: layer.gaussian_radius() }
    }

    /// The only element, when a shader can compute it on the spot instead of reading a texture.
    pub fn single(&self) -> Option<&Element> {
        match &self.elements[..] {
            [element] if element.combine == Combine::Write && self.gaussian_radius <= 0.0 => Some(element),
            _ => None,
        }
    }

    /// Whether distances have to be divided by their gradient, as after a blur or a union.
    pub fn is_uneven(&self) -> bool {
        self.gaussian_radius > 0.0 || self.elements.iter().any(|e| e.combine != Combine::Write)
    }
}

impl Element {
    /// Window pixels to the element's centred points, for a field placed in the window by `window`.
    pub fn from_window(&self, window: Affine) -> Option<Affine> {
        let inverse = window.after(self.placement).inverse()?;
        Some(
            Affine::scale(self.scale, self.scale)
                .after(Affine::translation(-self.center.x, -self.center.y))
                .after(inverse),
        )
    }

    /// The largest corner, as long as its curve really is.
    pub fn corner_extent(&self) -> f64 {
        let largest = self.radii.iter().fold(0.0, |largest: f64, radius| largest.max(radius.abs()));
        if self.radii.iter().any(|&radius| radius < 0.0) { largest * CORNER_REACH } else { largest }
    }
}

/// Active portal IDs during recursive traversal without allocating for the common 0- or 1-portal case.
enum PortalSet {
    None,
    One(usize),
    Many(Vec<usize>),
}

impl PortalSet {
    fn contains(&self, id: usize) -> bool {
        match self {
            Self::None => false,
            Self::One(only) => *only == id,
            Self::Many(ids) => ids.contains(&id),
        }
    }

    fn push(&mut self, id: usize) {
        match self {
            Self::None => *self = Self::One(id),
            Self::One(only) => *self = Self::Many(vec![*only, id]),
            Self::Many(ids) => ids.push(id),
        }
    }

    fn pop(&mut self) {
        match self {
            Self::None => {}
            Self::One(_) => *self = Self::None,
            Self::Many(ids) => {
                ids.pop();
            }
        }
    }
}

/// Finds the elements in drawing order, following portals to their source.
fn collect(parent: &Layer, placement: Affine, portals: &mut PortalSet, found: &mut Vec<(SdfElementLayer, Affine)>) {
    for layer in parent.sublayers() {
        collect_layer(&layer, placement.after(layer.placement()), portals, found);
    }
}

fn collect_layer(
    layer: &Layer,
    placement: Affine,
    portals: &mut PortalSet,
    found: &mut Vec<(SdfElementLayer, Affine)>,
) {
    match layer.role() {
        LayerRole::SdfElement(element) => {
            found.push((element, placement));
            return;
        }
        LayerRole::Portal(portal) => {
            // A portal met again inside its own source would never end.
            if let Some(source) = portal.source().filter(|_| !portals.contains(layer.id())) {
                portals.push(layer.id());
                let inner = placement.after(portal.source_placement(&source));
                collect_layer(&source, inner, portals, found);
                portals.pop();
            }
        }
        _ => {}
    }
    collect(layer, placement, portals, found);
}

/// The word layout of `SDFFieldInput`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FieldInput {
    pub atlas_rect: [f32; 4],
    pub sample_rect: [f32; 4],
    pub frame_min: [f32; 2],
    pub frame_max: [f32; 2],
    pub element_matrix: [f32; 4],
    pub element_offset: [f32; 2],
    pub half_size: [f32; 2],
    pub radii: [f32; 4],
    pub gradient_matrix: [f32; 4],
    pub blend: [f32; 2],
    pub ovalization: f32,
    pub per_corner: u32,
    pub inlined: u32,
    pub present: u32,
    pub padding: [u32; 2],
}

impl FieldInput {
    /// An element the shader computes itself.
    pub fn inline(element: &Element, window: Affine) -> Option<Self> {
        let map = element.from_window(window)?;
        Some(Self {
            element_matrix: linear(map),
            element_offset: [map.tx as f32, map.ty as f32],
            half_size: element.half_size.map(|v| v as f32),
            radii: element.radii.map(|v| v as f32),
            gradient_matrix: element.gradient_matrix.map(|v| v as f32),
            blend: element.blend.map(|v| v as f32),
            ovalization: element.ovalization as f32,
            per_corner: element.per_corner.into(),
            inlined: 1,
            present: 1,
            ..Self::default()
        })
    }
}

/// `Clip.wgsl`'s idea of a transform: a, b, c, d.
pub(crate) fn linear(map: Affine) -> [f32; 4] {
    [map.a as f32, map.b as f32, map.c as f32, map.d as f32]
}

/// A row of the element table `Field.wgsl` reads.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ElementRow {
    pub matrix: [f32; 4],
    pub offset: [f32; 2],
    pub half_size: [f32; 2],
    pub radii: [f32; 4],
    pub gradient_matrix: [f32; 4],
    pub blend: [f32; 2],
    pub ovalization: f32,
    pub grow: f32,
    pub per_corner: u32,
    pub combine: u32,
    pub padding: [u32; 2],
}

impl ElementRow {
    pub fn new(element: &Element, window: Affine) -> Option<Self> {
        let input = FieldInput::inline(element, window)?;
        Some(Self {
            matrix: input.element_matrix,
            offset: input.element_offset,
            half_size: input.half_size,
            radii: input.radii,
            gradient_matrix: input.gradient_matrix,
            blend: input.blend,
            ovalization: input.ovalization,
            grow: element.grow as f32,
            per_corner: input.per_corner,
            combine: element.combine as u32,
            padding: [0; 2],
        })
    }

    /// Whether this is the same shape as `other`, drawn at least as far past its edge.
    pub fn covers(&self, other: &Self) -> bool {
        self.grow >= other.grow && Self { grow: other.grow, ..*self } == *other
    }
}

/// A corner's response to light: how much stronger than linear it falls off.
pub(crate) fn lobe_bias(amount: f64) -> f32 {
    (1.0 / amount - 2.0) as f32
}

/// The word layout of `SDFDiffuseKeyFillHighlightUniforms`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct HighlightInput {
    pub field: FieldInput,
    pub key: [f32; 4],
    pub fill: [f32; 4],
    pub diffuse_key: [f32; 4],
    pub diffuse_fill: [f32; 4],
    pub key_color: [f32; 4],
    pub fill_color: [f32; 4],
    pub key_direction: [f32; 2],
    pub curvature: f32,
    pub effect_offset: f32,
    pub normalizes_distance: u32,
    pub padding: [u32; 3],
}

impl HighlightInput {
    pub fn new(light: &crate::layer::Highlight, field: FieldInput, effect_offset: f64, uneven: bool) -> Self {
        let lobe = |height: f64, spread: f64, amount: f64| [height as f32, spread.cos() as f32, lobe_bias(amount), 0.0];
        let sharp = lobe(light.height, light.spread, light.amount);
        let diffuse = lobe(
            light.height * light.diffuse_height_scale,
            light.spread * light.diffuse_spread_scale,
            light.amount * light.diffuse_amount_scale,
        );
        let color = light.color.premultiplied(1.0);
        Self {
            field,
            key: sharp,
            fill: sharp,
            diffuse_key: diffuse,
            diffuse_fill: diffuse,
            key_color: color,
            fill_color: color,
            key_direction: [light.angle.sin() as f32, -light.angle.cos() as f32],
            curvature: light.curvature as f32,
            effect_offset: effect_offset as f32,
            normalizes_distance: uneven.into(),
            padding: [0; 3],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{point, rect};
    use crate::layer::PortalLayer;

    fn capsule(frame: Rect) -> SdfElementLayer {
        let element = SdfElementLayer::new();
        element.set_frame(frame);
        element.set_corner_radius(frame.size.shorter_side() / 2.0);
        element.set_corner_curve(CornerCurve::Continuous);
        element
    }

    #[test]
    fn a_capsule_is_circular_along_its_short_side_only() {
        let layer = SdfLayer::new();
        layer.add_sublayer(&capsule(rect(0.0, 0.0, 100.0, 40.0)));
        let field = Field::new(&layer);
        let element = field.single().expect("one element needs no texture");
        assert_eq!(element.blend, [0.0, 1.0]);
        assert_eq!(element.radii, [-20.0; 4]);
    }

    #[test]
    fn elements_that_come_close_are_united() {
        let layer = SdfLayer::new();
        layer.add_sublayer(&capsule(rect(0.0, 0.0, 40.0, 40.0)));
        layer.add_sublayer(&capsule(rect(50.0, 0.0, 40.0, 40.0)));
        layer.add_sublayer(&capsule(rect(900.0, 0.0, 40.0, 40.0)));
        let combined: Vec<_> = Field::new(&layer).elements.iter().map(|e| e.combine).collect();
        assert_eq!(combined, [Combine::Write, Combine::Union, Combine::Write]);
    }

    #[test]
    fn a_window_pixel_maps_to_the_elements_centre() {
        let layer = SdfLayer::new();
        layer.add_sublayer(&capsule(rect(10.0, 20.0, 100.0, 40.0)));
        let field = Field::new(&layer);
        let window = Affine::translation(5.0, 5.0).after(Affine::scale(2.0, 2.0));
        let map = field.elements[0].from_window(window).unwrap();
        let center = window.apply(point(60.0, 40.0));
        assert_eq!(map.apply(center), point(0.0, 0.0));
        assert_eq!(map.apply(center + point(2.0, 0.0)), point(1.0, 0.0));
    }

    #[test]
    fn portals_lend_their_sources_elements() {
        let container = Layer::new();
        container.set_frame(rect(0.0, 0.0, 200.0, 100.0));
        container.add_sublayer(&capsule(rect(10.0, 20.0, 100.0, 40.0)));
        let portal = PortalLayer::new();
        portal.set_frame(rect(0.0, 0.0, 200.0, 100.0));
        portal.set_source(Some(&container));
        let layer = SdfLayer::new();
        layer.add_sublayer(&portal);
        let field = Field::new(&layer);
        assert_eq!(field.elements.len(), 1);
        assert_eq!(field.elements[0].placement.apply(point(0.0, 0.0)), point(10.0, 20.0));
    }

    /// Glass, clips, and pictures compute the corner in shaders of their own. Were one of them different, what
    /// lies in a piece of glass would no longer end where the glass does.
    #[test]
    fn every_shader_draws_the_same_corner() {
        for shader in [
            include_str!("../../uiui_shaders/wgsl/Clip.wgsl"),
            include_str!("../../uiui_shaders/wgsl/ipr/SDFElement.wgsl"),
            include_str!("../../uiui_shaders/wgsl/ipr/AnalyticImage.wgsl"),
            include_str!("../../uiui_shaders/wgsl/ipr/RoundedClipCoverage.wgsl"),
        ] {
            assert!(shader.contains(&format!(": f32 = {CORNER_REACH};")));
            assert!(shader.contains("(((-0.926735 * t + 3.157669) * t - 3.642645) * t + 1.268529) * t + 0.268474"));
        }
    }
}
