// Everything a layer draws itself: fills, shadows, glyphs, images and gradients, one instance each.

const KIND_FILL: u32 = 0u;
const KIND_SHADOW: u32 = 1u;
const KIND_MASK: u32 = 2u;
const KIND_IMAGE: u32 = 3u;
const KIND_GRADIENT: u32 = 4u;
const KIND_TEMPLATE: u32 = 5u;
const KIND_EMOJI: u32 = 6u;
const KIND_INNER_SHADOW: u32 = 7u;

struct Shape {
    /// The shape in its own points: left, top, right, bottom.
    @location(0) rect: vec4f,
    /// Its points to window pixels.
    @location(1) matrix: vec4f,
    /// The rest of that transform, then how far the drawn quad reaches past `rect`.
    @location(2) offset_outset: vec4f,
    @location(3) radii: vec4f,
    @location(4) blend_x: vec4f,
    @location(5) blend_y: vec4f,
    /// Premultiplied, with the layer's opacity in it.
    @location(6) color: vec4f,
    /// A gradient's end colour, premultiplied.
    @location(7) end_color: vec4f,
    /// Masks and images: rectangle in texels. Gradients: start and end point.
    @location(8) source: vec4f,
    /// Shadows: blur sigma, 1 to leave the shape itself out, then how far the shadow is moved.
    @location(9) parameters: vec4f,
    /// Kind, continuous corners, first clip, clip count.
    @location(10) flags: vec4u,
    /// Window pixels the quad keeps to, for shapes that are not turned: left, top, right, bottom.
    @location(11) part: vec4f,
}

struct ShapeOut {
    @builtin(position) position: vec4f,
    @location(0) local: vec2f,
    @location(1) @interpolate(flat) rect: vec4f,
    @location(2) @interpolate(flat) radii: vec4f,
    @location(3) @interpolate(flat) blend_x: vec4f,
    @location(4) @interpolate(flat) blend_y: vec4f,
    @location(5) @interpolate(flat) color: vec4f,
    @location(6) @interpolate(flat) end_color: vec4f,
    @location(7) @interpolate(flat) source: vec4f,
    @location(8) @interpolate(flat) parameters: vec4f,
    @location(9) @interpolate(flat) flags: vec4u,
}

@group(0) @binding(0) var shape_texture: texture_2d<f32>;
@group(0) @binding(2) var shape_sampler: sampler;

@vertex
fn shape_vertex(@builtin(vertex_index) index: u32, in: Shape) -> ShapeOut {
    let corner = vec2f(f32(index & 1u), f32((index >> 1u) & 1u));
    let outset = in.offset_outset.zw;
    var local = mix(in.rect.xy - outset, in.rect.zw + outset, corner);
    var pixel = vec2f(dot(in.matrix.xz, local), dot(in.matrix.yw, local)) + in.offset_outset.xy;
    if (all(in.matrix.yz == vec2f(0.0))) {
        pixel = clamp(pixel, in.part.xy, in.part.zw);
        local = (pixel - in.offset_outset.xy) / in.matrix.xw;
    }
    return ShapeOut(
        target_position(pixel), local, in.rect, in.radii, in.blend_x, in.blend_y, in.color, in.end_color,
        in.source, in.parameters, in.flags
    );
}

fn error_function(x: vec2f) -> vec2f {
    let s = sign(x);
    let a = abs(x);
    let r = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    let r2 = r * r;
    return s - s / (r2 * r2);
}

/// The Gaussian blur of a rounded rectangle: exact along x, summed over rows along y.
fn blurred_box(q: vec2f, half_size: vec2f, radii: vec4f, sigma: f32) -> f32 {
    let side_radii = select(radii.xy, radii.wz, q.x > 0.0);
    let radius = select(side_radii.x, side_radii.y, q.y > 0.0);
    let half_y_minus_r = half_size.y - radius;
    let half_x_minus_r = half_size.x - radius;
    let radius_sq = radius * radius;
    let inv_sigma_sqrt2 = 0.70710678 / sigma;
    let neg_inv_2sigma2 = -0.5 / (sigma * sigma);
    let low = clamp(-3.0 * sigma, q.y - half_size.y, q.y + half_size.y);
    let high = clamp(3.0 * sigma, q.y - half_size.y, q.y + half_size.y);
    let step = (high - low) / 8.0;
    var y = low + 0.5 * step;
    var sum = 0.0;
    for (var index = 0; index < 8; index += 1) {
        let row = q.y - y;
        let delta = min(half_y_minus_r - abs(row), 0.0);
        let half_width = half_x_minus_r + sqrt(max(0.0, radius_sq - delta * delta));
        let edges = 0.5 + 0.5 * error_function((q.x + vec2f(-half_width, half_width)) * inv_sigma_sqrt2);
        sum += (edges.y - edges.x) * exp(y * y * neg_inv_2sigma2) * step;
        y += step;
    }
    return saturate(sum / (2.50662827 * sigma));
}

/// The coverage correction of Skia's `SkMaskGamma`, for a device gamma of 2.2 and a contrast of 0.5.
/// `grayscale_text_alpha` in GPUI's own shaders is the same, so text keeps its weight inside glass.
fn glyph_coverage(raw: f32, color: vec4f) -> f32 {
    let straight = saturate(color.rgb / max(color.a, 1e-4));
    let luminance = dot(straight, vec3f(0.2126, 0.7152, 0.0722));
    // Skia keeps three bits of the luminance.
    let level = u32(floor(luminance * 255.0 / 32.0));
    let source = f32(level) * (1.0 / 7.0);
    // Not `1 - source`: that can end up below zero for white, which has no power.
    let behind = f32(7u - level) * (1.0 / 7.0);
    // Exact pow(f32(i) / 7.0, 2.2) for i = 0..=7.
    var linear_lut = array<f32, 8>(
        0.0,
        0.013828794,
        0.063540452,
        0.155042611,
        0.291955252,
        0.476999937,
        0.712388767,
        1.0,
    );
    let linear_source = linear_lut[level];
    let linear_behind = linear_lut[7u - level];
    let contrasted = raw + (1.0 - raw) * 0.5 * linear_behind * raw;
    let blended = pow(mix(linear_behind, linear_source, contrasted), 1.0 / 2.2);
    return saturate((blended - behind) / (source - behind));
}

fn image_texel(local: vec2f, rect: vec4f, source: vec4f) -> vec4f {
    let t = (local - rect.xy) / (rect.zw - rect.xy);
    // Never reads past the outermost texels, where another glyph may lie.
    let texel = clamp(mix(source.xy, source.zw, t), source.xy + 0.5, source.zw - 0.5);
    return textureSampleLevel(shape_texture, shape_sampler, texel / vec2f(textureDimensions(shape_texture)), 0.0);
}

fn gradient_color(in: ShapeOut) -> vec4f {
    let axis = in.source.zw - in.source.xy;
    let along = saturate(dot(in.local - in.source.xy, axis) / max(dot(axis, axis), 1e-12));
    return mix(in.color, in.end_color, along);
}

/// The inside of a large shape, where no edge and no clip is near.
@fragment
fn shape_inside_fragment(in: ShapeOut) -> @location(0) vec4f {
    switch (in.flags.x) {
        case KIND_IMAGE: {
            return image_texel(in.local, in.rect, in.source) * in.color;
        }
        case KIND_GRADIENT: {
            return gradient_color(in);
        }
        default: {
            return in.color;
        }
    }
}

@fragment
fn shape_fragment(in: ShapeOut) -> @location(0) vec4f {
    let half_size = 0.5 * (in.rect.zw - in.rect.xy);
    let q = in.local - 0.5 * (in.rect.xy + in.rect.zw);
    let kind = in.flags.x;
    // The rectangle of a shadow is moved, the shape that casts it is not.
    let unmoved = q + select(vec2f(0.0), in.parameters.zw, kind == KIND_SHADOW);
    let coverage = rounded_coverage(
        unmoved, fwidth(in.local), half_size, in.radii, in.blend_x, in.blend_y, in.flags.y != 0u
    );
    let clipped = clip_coverage(window_pixel(in.position), in.flags.z, in.flags.w);
    if (clipped <= 0.0) {
        return vec4f(0.0);
    }
    switch (kind) {
        case KIND_SHADOW: {
            let kept = 1.0 - coverage * in.parameters.y;
            if (kept <= 0.0) {
                return vec4f(0.0);
            }
            return in.color * (blurred_box(q, half_size, in.radii, in.parameters.x) * kept * clipped);
        }
        case KIND_INNER_SHADOW: {
            if (coverage <= 0.0) {
                return vec4f(0.0);
            }
            let light = blurred_box(q - in.parameters.zw, half_size, in.radii, in.parameters.x);
            return in.color * ((1.0 - light) * coverage * clipped);
        }
        case KIND_MASK: {
            if (coverage <= 0.0) {
                return vec4f(0.0);
            }
            let sampled = image_texel(in.local, in.rect, in.source);
            // The weight of text goes by the colour it ends up with.
            return in.color * (glyph_coverage(sampled.r, in.end_color) * coverage * clipped);
        }
        case KIND_EMOJI: {
            if (coverage <= 0.0) {
                return vec4f(0.0);
            }
            let sampled = image_texel(in.local, in.rect, in.source);
            return vec4f(sampled.rgb * sampled.a, sampled.a) * (in.color.a * coverage * clipped);
        }
        case KIND_IMAGE: {
            if (coverage <= 0.0) {
                return vec4f(0.0);
            }
            let sampled = image_texel(in.local, in.rect, in.source);
            return sampled * in.color * (coverage * clipped);
        }
        case KIND_TEMPLATE: {
            if (coverage <= 0.0) {
                return vec4f(0.0);
            }
            let sampled = image_texel(in.local, in.rect, in.source);
            return in.color * (sampled.a * coverage * clipped);
        }
        case KIND_GRADIENT: {
            return gradient_color(in) * (coverage * clipped);
        }
        default: {
            return in.color * (coverage * clipped);
        }
    }
}
