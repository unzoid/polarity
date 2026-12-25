//! The inputs of the glass shader and how they are packed. The arithmetic is that of IPR's
//! GlassBackgroundRender.cpp and VariableBlurRender.cpp (MIT, Copyright (c) 2026 ktiays).

use crate::color::{Color, ColorMatrix};
use crate::field::{Element, FieldInput, GAUSSIAN_REACH, lobe_bias};
use crate::geometry::{Affine, Point, Rect, point};

/// Blur radii are given in points and read from the chain this much wider.
const RADIUS_SCALE: f64 = 1.6;

/// Everything the glass background can do. Lengths are points, distances are negative inside the
/// shape, angles are radians.
#[derive(Clone, Debug, PartialEq)]
pub struct GlassInputs {
    pub inner_refraction_amount: f64,
    pub inner_refraction_height: f64,
    pub outer_refraction_amount: f64,
    pub outer_refraction_height: f64,
    pub refraction_distances: [f64; 2],
    pub refraction_opacity: f64,
    pub blur_radius: f64,
    pub blur_opacities: [f64; 4],
    pub blur_distances: [f64; 4],
    pub fill_blur_radius: f64,
    pub fill_darken_opacity: f64,
    pub fill_lighten_opacity: f64,
    pub fill_normal_opacity: f64,
    pub bleed_amount: f64,
    pub bleed_height: f64,
    pub bleed_blur_radius: f64,
    pub bleed_opacity: f64,
    pub bleed_distances: [f64; 2],
    pub bleed_transfer: Transfer,
    pub bleed_darkens: bool,
    pub face_transfer: Transfer,
    /// Straight, laid over the face.
    pub face_fill: Color,
    pub face_opacity: f64,
    pub face_max_luminance: f64,
    pub shadow_opacity: f64,
    pub shadow_radius: f64,
    pub shadow_offset: Point,
    pub shadow_color: Color,
    pub ring_width: f64,
    pub ring_blur_radius: f64,
    pub ring_opacity: f64,
    pub ring_mask: f64,
    pub ring_offset: f64,
    pub light_height: f64,
    pub light_angle: f64,
    pub light_spread: f64,
    pub light_amount: f64,
    pub light_offset: f64,
    pub light_color_bias: f64,
}

/// What glass does to its own edge once it is drawn. Lengths are points, distances are negative
/// inside the shape, angles are radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ForegroundInputs {
    pub refraction_amount: f64,
    pub refraction_height: f64,
    pub refraction_offset: f64,
    pub aberration_amount: f64,
    pub aberration_height: f64,
    pub aberration_offset: f64,
    pub aberration_angle: f64,
    pub edge_distances: [f64; 2],
    /// How much of the picture below shows through at the two distances.
    pub edge_opacities: [f64; 2],
}

/// Maps black and white to new luminances and scales the colour around them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transfer {
    pub white: f64,
    pub black: f64,
    pub saturation: f64,
}

impl Default for GlassInputs {
    /// Clear glass: only the bend at its edge.
    fn default() -> Self {
        Self {
            inner_refraction_amount: -12.0,
            inner_refraction_height: 20.0,
            outer_refraction_amount: 0.0,
            outer_refraction_height: 0.0,
            refraction_distances: [-1.0, 0.0],
            refraction_opacity: 0.0,
            blur_radius: 0.0,
            blur_opacities: [0.0; 4],
            blur_distances: [-40.0, -20.0, -8.0, -2.0],
            fill_blur_radius: 0.0,
            fill_darken_opacity: 0.0,
            fill_lighten_opacity: 0.0,
            fill_normal_opacity: 0.0,
            bleed_amount: 0.0,
            bleed_height: 0.0,
            bleed_blur_radius: 0.0,
            bleed_opacity: 0.0,
            bleed_distances: [1.0, 0.0],
            bleed_transfer: Transfer { white: 1.0, black: 0.9, saturation: 1.2 },
            bleed_darkens: true,
            face_transfer: Transfer { white: 1.0, black: 0.0, saturation: 1.0 },
            face_fill: Color::CLEAR,
            face_opacity: 1.0,
            face_max_luminance: 1.0,
            shadow_opacity: 0.0,
            shadow_radius: 25.0,
            shadow_offset: point(0.0, 0.0),
            shadow_color: Color::CLEAR,
            ring_width: 0.0,
            ring_blur_radius: 0.0,
            ring_opacity: 0.0,
            ring_mask: 1.0,
            ring_offset: 0.0,
            light_height: 0.0,
            light_angle: 0.0,
            light_spread: 0.0,
            light_amount: 0.0,
            light_offset: 0.0,
            light_color_bias: 0.0,
        }
    }
}

/// The blur radii a glass reads, before the wider scale of the chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BlurRadii {
    pub smallest: f64,
    pub largest: f64,
    pub fill: bool,
}

impl GlassInputs {
    fn has_fill(&self) -> bool {
        self.fill_darken_opacity > 0.0 || self.fill_lighten_opacity > 0.0 || self.fill_normal_opacity > 0.0
    }

    fn bleed_radius_read(&self) -> f64 {
        if self.bleed_opacity > 0.0 { self.bleed_blur_radius * 0.5 } else { 0.0 }
    }

    pub(crate) fn blur_radii(&self) -> BlurRadii {
        let of =
            |pick: fn(f64, f64) -> f64| self.blur_radius * self.blur_opacities.into_iter().reduce(pick).unwrap_or(0.0);
        let mut radii = BlurRadii { smallest: of(f64::min), largest: of(f64::max), fill: self.has_fill() };
        let mut widen = |radius: f64| {
            radii.smallest = radii.smallest.min(radius);
            radii.largest = radii.largest.max(radius);
        };
        if self.bleed_opacity > 0.0 {
            widen(self.bleed_radius_read());
        }
        if self.has_fill() {
            widen(self.fill_blur_radius);
        }
        radii
    }

    fn ring_reach(&self) -> f64 {
        let opacity = self.ring_opacity * (1.0 - self.ring_mask.min(0.0));
        self.ring_blur_radius * std::f64::consts::SQRT_2 * gaussian_expansion(opacity)
    }

    /// What the glass covers when its shape fills `bounds`, light and shadows included.
    pub fn covered(&self, bounds: Rect) -> Rect {
        let mut covered = bounds.union(bounds.outset(-self.light_offset)).union(
            bounds.outset(self.shadow_radius * gaussian_expansion(self.shadow_opacity)).offset(self.shadow_offset),
        );
        if self.ring_mask < 1.0 {
            covered = covered.union(bounds.outset(self.ring_reach()).offset(point(0.0, self.ring_offset)));
        }
        covered
    }
}

/// How many sigmas of a shadow can still be seen at an opacity.
fn gaussian_expansion(amount: f64) -> f64 {
    if amount >= 0.505 {
        1.65 + (amount - 0.505) * (0.05 / 0.495)
    } else if amount > 0.005 {
        (0.3 * (2.0 * (amount - 0.005)).ln() + 1.65).max(0.0)
    } else {
        0.0
    }
}

/// Luminance mapped from black..white, chroma scaled, then `fill` laid over the result.
fn transfer_matrix(transfer: Transfer, fill: Color) -> ColorMatrix {
    let keep = 1.0 - fill.alpha;
    let [red, green, blue, alpha] = fill.premultiplied(1.0);
    let (white, black) = (transfer.white as f32, transfer.black as f32);
    let saturation = transfer.saturation as f32;
    if white == 1.0 && black == 0.0 && saturation == 1.0 {
        #[rustfmt::skip]
        return ColorMatrix([
            keep, 0.0, 0.0, 0.0, red,
            0.0, keep, 0.0, 0.0, green,
            0.0, 0.0, keep, 0.0, blue,
            0.0, 0.0, 0.0, keep + alpha, 0.0,
        ]);
    }
    // Exact Rec.709 expansion of FROM_YCC * map * TO_YCC:
    // out = saturation * rgb + ((white - black) - saturation) * dot(LUMA, rgb) + black.
    let k = (white - black) - saturation;
    let (kr, kg, kb) = (k * 0.2126 * keep, k * 0.7152 * keep, k * 0.0722 * keep);
    let s = saturation * keep;
    let bias = black * keep;
    #[rustfmt::skip]
    return ColorMatrix([
        kr + s, kg, kb, 0.0, bias + red,
        kr, kg + s, kb, 0.0, bias + green,
        kr, kg, kb + s, 0.0, bias + blue,
        0.0, 0.0, 0.0, keep + alpha, 0.0,
    ]);
}

/// Rounds to the nearest half-precision number.
fn half(value: f32) -> u32 {
    let bits = value.to_bits();
    let sign = (bits >> 16) & 0x8000;
    let magnitude = bits & 0x7fff_ffff;
    if magnitude >= 0x4780_0000 {
        return sign | 0x7c00;
    }
    if magnitude < 0x3880_0000 {
        // Smaller than any normal half: a multiple of 2^-24.
        return sign | (f32::from_bits(magnitude) * 16_777_216.0).round_ties_even() as u32;
    }
    let rebased = magnitude - 0x3800_0000;
    let odd = (rebased >> 13) & 1;
    sign | ((rebased + 0x0fff + odd) >> 13)
}

/// The first three rows as halves: red, green, blue, bias.
fn packed_rows(matrix: &ColorMatrix) -> [u32; 6] {
    let mut out = [0; 6];
    for row in 0..3 {
        let m = &matrix.0[5 * row..5 * row + 5];
        out[2 * row] = half(m[0]) | half(m[1]) << 16;
        out[2 * row + 1] = half(m[2]) | half(m[4]) << 16;
    }
    out
}

/// The word layout of `GlassBackgroundUniforms`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GlassUniforms {
    displacement: [f32; 4],
    inner_refraction: [f32; 2],
    outer_refraction: [f32; 2],
    refraction_distances: [f32; 2],
    blur_radius: f32,
    bleed_blur_radius: f32,
    bleed: [f32; 2],
    vibrant_shadow: [f32; 2],
    shadow_offset: [f32; 2],
    shadow_blur_radius: f32,
    shadow_inverse_radius: f32,
    face_matrix: [u32; 6],
    bleed_matrix: [u32; 6],
    shadow_matrix: [u32; 6],
    shadow_contribution: f32,
    shadow_face_opacity: f32,
    blur_alphas: [f32; 4],
    blur_distances: [f32; 4],
    bleed_distances: [f32; 2],
    bleed_opacity: f32,
    face_opacity: f32,
    bleed_darken: [f32; 2],
    shadow_distance_offset: f32,
    shadow_opacity: f32,
    refraction_opacity: f32,
    holding_tone: f32,
    sdr_gradient: [f32; 2],
    ring_offset: [f32; 2],
    ring_width: f32,
    ring_radius: f32,
    ring_opacity: f32,
    ring_mask: f32,
    light_direction: [f32; 2],
    light_height: f32,
    light_cosine: f32,
    light_bias: f32,
    light_offset: f32,
    light_color_bias: f32,
    fill_blur_radius: f32,
    fill_lighten: f32,
    fill_darken: f32,
    fill_normal: f32,
    aberration: [f32; 3],
}

/// The word layout of `GlassBackgroundExtension`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GlassExtension {
    inverse_aberration_height: f32,
    aberration_offset: f32,
    sdr_white: f32,
    clamp_limit: f32,
    luminance_complement: f32,
    preserves_hue: u32,
    has_fill: u32,
    stroke_mode: u32,
    light_reaches_out: u32,
    has_color_bias: u32,
}

/// The word layout of `GlassDrawUniforms`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GlassDraw {
    pub field: FieldInput,
    pub source_map: [f32; 4],
    pub source_texture_map: [f32; 4],
    pub source_clamp: [f32; 4],
    pub shape_map: [f32; 4],
    pub shape_clamp: [f32; 4],
    pub quad: [f32; 4],
    pub part_half_extent: [f32; 2],
    pub part_inner: [f32; 2],
    pub outer_rect: [f32; 4],
    pub per_corner: u32,
    pub nine_parts: u32,
    pub draws_center: u32,
    pub outer_parts: u32,
    pub edr_scale: f32,
    /// Added for this port: glass can fade and be clipped like any other layer.
    pub opacity: f32,
    pub first_clip: u32,
    pub clip_count: u32,
}

/// Where the glass reads its shape.
pub(crate) enum ShapeSpace {
    /// The shader computes the element, whose own points reach the field's through this transform.
    Element(Affine),
    /// A texture of window pixels this large.
    Texture([f32; 2]),
}

/// How far the blurred backdrop's texels and window pixels are apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SourceSpace {
    /// Texels per window pixel.
    pub scale: f32,
    pub size: [f32; 2],
}

impl SourceSpace {
    /// Moves of a point of the field to moves in the source, both in parts of its size.
    fn displacement(self, window: Affine) -> [f32; 4] {
        let (across, down) = (self.scale / self.size[0], self.scale / self.size[1]);
        [window.a as f32 * across, window.c as f32 * across, window.b as f32 * down, window.d as f32 * down]
    }
}

pub(crate) struct Packed {
    pub uniforms: GlassUniforms,
    pub extension: GlassExtension,
    /// Which of the eight compiled variants shades it.
    pub variant: usize,
}

/// `window` maps the field's points to window pixels.
pub(crate) fn pack(inputs: &GlassInputs, window: Affine, source: SourceSpace, shape: ShapeSpace) -> Packed {
    let (scale_x, scale_y) = (window.a.hypot(window.b), window.c.hypot(window.d));
    let largest_scale = scale_x.max(scale_y) as f32;
    let (shadow_offset, ring_offset) = match shape {
        ShapeSpace::Element(placement) => {
            let inverse = Affine { tx: 0.0, ty: 0.0, ..placement }.inverse().unwrap_or(Affine::IDENTITY);
            (inverse.apply(inputs.shadow_offset), inverse.apply(point(0.0, inputs.ring_offset)))
        }
        ShapeSpace::Texture([width, height]) => {
            let linear = Affine { tx: 0.0, ty: 0.0, ..window };
            let to_uv = |offset: Point| {
                let moved = linear.apply(offset);
                point(moved.x / f64::from(width), moved.y / f64::from(height))
            };
            (to_uv(inputs.shadow_offset), to_uv(point(0.0, inputs.ring_offset)))
        }
    };
    let negated = |offset: Point| [-offset.x as f32, -offset.y as f32];
    let radius = source.scale * RADIUS_SCALE as f32 * largest_scale;
    let [o0, o1, o2, o3] = inputs.blur_opacities.map(|v| v as f32);

    let clamped = |value: f64| value.clamp(0.0, 1.0) as f32;
    let (mut lighten, mut darken) = (clamped(inputs.fill_lighten_opacity), clamped(inputs.fill_darken_opacity));
    if lighten + darken > 1.0 {
        let sum = lighten + darken;
        lighten /= sum;
        darken /= sum;
    }
    let lit = inputs.light_amount > 0.0;
    let light_height = if lit { inputs.light_height as f32 } else { 0.0 };
    let light_offset = if lit { inputs.light_offset as f32 } else { 0.0 };
    let uniforms = GlassUniforms {
        displacement: source.displacement(window),
        inner_refraction: [inputs.inner_refraction_amount as f32, (1.0 / inputs.inner_refraction_height) as f32],
        outer_refraction: [inputs.outer_refraction_amount as f32, (1.0 / inputs.outer_refraction_height) as f32],
        refraction_distances: inputs.refraction_distances.map(|v| v as f32),
        blur_radius: inputs.blur_radius as f32 * radius,
        bleed_blur_radius: inputs.bleed_radius_read() as f32 * radius,
        bleed: [inputs.bleed_amount as f32, (1.0 / inputs.bleed_height) as f32],
        vibrant_shadow: [200.0, 1.0 / 250.0],
        shadow_offset: negated(shadow_offset),
        shadow_blur_radius: 0.0,
        shadow_inverse_radius: (1.0 / inputs.shadow_radius) as f32,
        face_matrix: if clamped(inputs.face_opacity) > 0.0 {
            packed_rows(&transfer_matrix(inputs.face_transfer, inputs.face_fill))
        } else {
            [0; 6]
        },
        bleed_matrix: if clamped(inputs.bleed_opacity) > 0.0 {
            packed_rows(&transfer_matrix(inputs.bleed_transfer, Color::CLEAR))
        } else {
            [0; 6]
        },
        shadow_matrix: {
            // `shadowContribution` is patched false in `uiui_shaders/build.rs`, so only the bias column is read.
            let [red, green, blue, _] = inputs.shadow_color.premultiplied(1.0);
            [0, half(red) << 16, 0, half(green) << 16, 0, half(blue) << 16]
        },
        shadow_contribution: 0.0,
        shadow_face_opacity: inputs.shadow_color.alpha,
        blur_alphas: [o0, o0 - o1, o1 - o2, o2 - o3],
        blur_distances: inputs.blur_distances.map(|v| v as f32),
        bleed_distances: inputs.bleed_distances.map(|v| v as f32),
        bleed_opacity: clamped(inputs.bleed_opacity),
        face_opacity: clamped(inputs.face_opacity),
        bleed_darken: if inputs.bleed_darkens { [1.0, 0.0] } else { [-1.0, 1.0] },
        shadow_distance_offset: -50.0,
        shadow_opacity: clamped(inputs.shadow_opacity),
        refraction_opacity: inputs.refraction_opacity as f32,
        holding_tone: 0.0,
        sdr_gradient: [-2.5, 1.0],
        ring_offset: negated(ring_offset),
        ring_width: inputs.ring_width as f32,
        ring_radius: inputs.ring_blur_radius as f32,
        ring_opacity: clamped(inputs.ring_opacity),
        ring_mask: inputs.ring_mask as f32,
        light_direction: [inputs.light_angle.sin() as f32, -inputs.light_angle.cos() as f32],
        light_height,
        light_cosine: inputs.light_spread.cos() as f32,
        light_bias: lobe_bias(inputs.light_amount),
        light_offset,
        light_color_bias: inputs.light_color_bias as f32,
        fill_blur_radius: if inputs.has_fill() { inputs.fill_blur_radius as f32 * radius } else { 0.0 },
        fill_lighten: lighten,
        fill_darken: darken,
        fill_normal: clamped(inputs.fill_normal_opacity),
        aberration: [0.0, 1.0, 0.0],
    };
    let extension = GlassExtension {
        inverse_aberration_height: 1.0 / 20.0,
        aberration_offset: 0.0,
        sdr_white: 0.97,
        clamp_limit: 0.0,
        luminance_complement: 1.0 - clamped(inputs.face_max_luminance),
        preserves_hue: 0,
        has_fill: inputs.has_fill().into(),
        stroke_mode: ((light_height + light_offset).abs() < 0.001 && light_offset < 0.0).into(),
        light_reaches_out: (light_offset < 0.0).into(),
        has_color_bias: (inputs.light_color_bias != 0.0).into(),
    };
    let effects = uniforms.bleed_opacity != 0.0;
    let refraction = inputs.outer_refraction_amount != 0.0
        || inputs.inner_refraction_amount != 0.0
        || (inputs.blur_radius != 0.0 && (o0 != o1 || o1 != o2 || o2 != o3));
    let controls = uniforms.ring_opacity != 0.0 || inputs.has_fill() || light_height != 0.0;
    Packed {
        uniforms,
        extension,
        variant: usize::from(effects) | usize::from(refraction) << 1 | usize::from(controls) << 2,
    }
}

impl ForegroundInputs {
    /// Without any bend it draws what is there already.
    pub(crate) fn is_visible(&self) -> bool {
        self.refraction_amount != 0.0 || self.aberration_amount != 0.0
    }

    pub(crate) fn outset(&self) -> f64 {
        self.refraction_amount.abs().max(self.aberration_amount.abs())
    }
}

/// The word layout of `GlassForegroundUniforms`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ForegroundUniforms {
    displacement: [f32; 4],
    refraction_amount: f32,
    inverse_refraction_height: f32,
    refraction_offset: f32,
    aberration_amount: f32,
    inverse_aberration_height: f32,
    aberration_offset: f32,
    aberration_direction: [f32; 2],
    edge_distances: [f32; 2],
    edge_opacities: [f32; 2],
    refraction_direction: [f32; 2],
}

/// `window` maps the field's points to window pixels.
pub(crate) fn pack_foreground(inputs: &ForegroundInputs, window: Affine, source: SourceSpace) -> ForegroundUniforms {
    ForegroundUniforms {
        displacement: source.displacement(window),
        refraction_amount: inputs.refraction_amount as f32,
        inverse_refraction_height: (1.0 / inputs.refraction_height) as f32,
        refraction_offset: inputs.refraction_offset as f32,
        aberration_amount: inputs.aberration_amount as f32,
        inverse_aberration_height: (1.0 / inputs.aberration_height) as f32,
        aberration_offset: inputs.aberration_offset as f32,
        aberration_direction: [inputs.aberration_angle.cos() as f32, inputs.aberration_angle.sin() as f32],
        edge_distances: inputs.edge_distances.map(|v| v as f32),
        edge_opacities: inputs.edge_opacities.map(|v| v.clamp(0.0, 1.0) as f32),
        refraction_direction: [1.0, 0.0],
    }
}

/// The part of a glass's draw that its one shape decides. `grow` is how far its light reaches out.
pub(crate) fn place_element(draw: &mut GlassDraw, element: &Element, grow: f64) -> Rect {
    let half = [element.half_size[0] + grow, element.half_size[1] + grow];
    let reach = element.corner_extent() + grow;
    draw.part_half_extent = half.map(|v| v as f32);
    draw.nine_parts = (reach < half[0].max(half[1])).into();
    draw.part_inner = half.map(|v| (v - reach.min(v)) as f32);
    draw.draws_center = 1;
    draw.per_corner = element.per_corner.into();
    shape_of(element).outset(grow)
}

fn shape_of(element: &Element) -> Rect {
    Rect::from_edges(-element.half_size[0], -element.half_size[1], element.half_size[0], element.half_size[1])
}

/// Like [`place_element`], for glass that also draws light and shadows around its shape.
pub(crate) fn place_lit_element(draw: &mut GlassDraw, element: &Element, inputs: &GlassInputs, outer: f64) -> Rect {
    let grown = place_element(draw, element, (-inputs.light_offset).min(outer));
    draw.outer_parts = 1;
    let shape = shape_of(element);
    let inverse = Affine { tx: 0.0, ty: 0.0, ..element.placement }.inverse().unwrap_or(Affine::IDENTITY);
    let moved = |offset: Point| {
        let offset = inverse.apply(offset);
        point(offset.x * element.scale, offset.y * element.scale)
    };
    let mut covered = grown.union(shape.outset(2.0 * inputs.shadow_radius).offset(moved(inputs.shadow_offset)));
    if inputs.ring_mask < 1.0 && inputs.ring_reach() > 0.0 {
        covered = covered.union(shape.outset(inputs.ring_reach()).offset(moved(point(0.0, inputs.ring_offset))));
    }
    draw.outer_rect = [covered.min_x() as f32, covered.min_y() as f32, covered.max_x() as f32, covered.max_y() as f32];
    covered
}

/// A blurred copy of a capture at every width, one mip level per doubling.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChainLayout {
    /// Where the capture's first texel lies in the full-size level.
    pub origin: [f64; 2],
    /// Of the first level the chain holds.
    pub size: [u32; 2],
    pub levels: u32,
    /// The first level is already half as large as the capture, as nothing reads it sharp.
    pub skips_base: bool,
}

/// `size` is the capture's in texels, `anchor` its place on the window's grid, and the radii are in
/// its texels.
pub(crate) fn chain_layout(size: [f64; 2], anchor: [f64; 2], radii: BlurRadii) -> Option<ChainLayout> {
    if radii.largest <= 0.0 || size[0] <= 0.0 || size[1] <= 0.0 {
        return None;
    }
    let by_side = size[0].max(size[1]).max(1.0).log2().floor() as i32 + 1;
    let by_radius = ((RADIUS_SCALE * radii.largest).log2().ceil().max(0.0) as i32 + 1).max(2);
    let levels = by_side.min(by_radius);
    let first = ((RADIUS_SCALE * radii.smallest).max(1e-9).log2().floor().max(0.0) as i32).min(levels - 1);
    let skips_base = first > 0;
    let alignment = f64::from(1 << levels.min(if radii.fill { 6 } else { 7 }));
    let outset = GAUSSIAN_REACH * radii.largest;
    let low: [f64; 2] = std::array::from_fn(|i| ((anchor[i] - outset) / alignment).floor() * alignment - anchor[i]);
    let high: [f64; 2] =
        std::array::from_fn(|i| ((anchor[i] + size[i] + outset) / alignment).ceil() * alignment - anchor[i]);
    let shift = u32::from(skips_base);
    Some(ChainLayout {
        origin: low.map(|v| -v),
        size: std::array::from_fn(|i| (high[i] - low[i]) as u32 >> shift),
        levels: levels as u32 - shift,
        skips_base,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_round_to_the_nearest() {
        assert_eq!(half(1.0), 0x3c00);
        assert_eq!(half(-2.0), 0xc000);
        assert_eq!(half(0.0), 0);
        assert_eq!(half(65504.0), 0x7bff);
        assert_eq!(half(1.0 + 1.0 / 2048.0), 0x3c00);
        assert_eq!(half(1.0 + 3.0 / 2048.0), 0x3c02);
        assert_eq!(half(2.0f32.powi(-24)), 1);
    }

    #[test]
    fn a_neutral_transfer_changes_no_colour() {
        let neutral = Transfer { white: 1.0, black: 0.0, saturation: 1.0 };
        let matrix = transfer_matrix(neutral, Color::CLEAR);
        for (value, expected) in matrix.0.iter().zip(ColorMatrix::IDENTITY.0) {
            assert!((value - expected).abs() < 2e-3, "{matrix:?}");
        }
    }

    #[test]
    fn uniforms_have_the_shaders_sizes() {
        assert_eq!(size_of::<GlassUniforms>(), 80 * 4);
        assert_eq!(size_of::<GlassExtension>(), 10 * 4);
        assert_eq!(size_of::<GlassDraw>(), 76 * 4);
        assert_eq!(size_of::<ForegroundUniforms>(), 18 * 4);
    }

    #[test]
    fn a_chain_stays_on_the_windows_grid() {
        let radii = BlurRadii { smallest: 2.0, largest: 8.0, fill: true };
        let at = |x: f64| chain_layout([100.0, 40.0], [x, 0.0], radii).unwrap();
        let (first, second) = (at(10.0), at(11.0));
        assert!(first.skips_base);
        // The capture moves inside the chain, not the chain's texels in the window.
        assert_eq!((10.0 - first.origin[0]) % 16.0, 0.0);
        assert_eq!((11.0 - second.origin[0]) % 16.0, 0.0);
    }
}
