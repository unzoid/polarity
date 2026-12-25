// Rounded shapes and the clips that cut them, shared by everything drawn into the window.
// The corner formulas are those of IPR's RoundedClipCoverage.wgsl (MIT, Copyright (c) 2026 ktiays).

const E: f32 = 1.516390;
const INSET: f32 = E - 1.0;
const INVERSE_E: f32 = 1.0 / E;

struct Clip {
    /// Window pixels to the clip's own points, measured from its centre.
    matrix: vec4f,
    offset: vec2f,
    half_size: vec2f,
    /// Top left, bottom left, bottom right, top right.
    radii: vec4f,
    blend_x: vec4f,
    blend_y: vec4f,
    continuous: u32,
}

@group(0) @binding(21) var<storage, read> clips: array<Clip>;

fn corner_quartic(t: f32) -> f32 {
    return (((-0.5398552 * t + 1.8142069) * t - 1.9336953) * t + 0.3369532) * t + 0.4460091;
}

fn circular_offset(u: vec2f) -> f32 {
    return INVERSE_E * (length(max(E * u - INSET, vec2f(0.0))) - 1.0);
}

fn box_distance(q: vec2f, half_size: vec2f, radius: f32) -> f32 {
    let d = abs(q) - (half_size - radius);
    let interior = max(d.x, d.y);
    return select(interior, length(max(d, vec2f(0.0))), interior > 0.0) - radius;
}

fn continuous_distance(q: vec2f, half_size: vec2f, radius: f32, blend: vec2f) -> f32 {
    let expanded = E * radius;
    let d = abs(q) - half_size + expanded;
    if (min(d.x, d.y) <= 0.0) {
        return max(d.x, d.y) - expanded;
    }
    let u = d / expanded;
    let t = min(u.x, u.y) / max(u.x, u.y);
    let value = length(u) - 1.0 / (1.0 - t * t * corner_quartic(t));
    let weight = select(blend.y, blend.x, u.y > u.x);
    return expanded * mix(value, circular_offset(u), weight);
}

fn uneven_corner(q: vec2f, half_size: vec2f, radius: f32, blend: vec2f, side: vec2f, footprint: vec2f) -> f32 {
    let expanded = E * max(vec2f(radius), 0.5 * footprint);
    let u = max((side * q - half_size + expanded) / expanded, vec2f(0.0));
    let largest = max(u.x, u.y);
    let t = select(0.0, saturate(min(u.x, u.y) / largest), largest > 0.0);
    let value = length(u) - 1.0 / (1.0 - t * t * corner_quartic(t));
    let weight = select(blend.y, blend.x, u.y > u.x);
    let field = mix(value, circular_offset(u), weight);
    return saturate(0.5 - field / max(fwidth(field), 1e-4));
}

/// How much of the pixel around `q` a rounded rectangle centred on the origin covers. `footprint` is
/// the size of the pixel in the rectangle's own units.
fn rounded_coverage(
    q: vec2f,
    footprint: vec2f,
    half_size: vec2f,
    radii: vec4f,
    blend_x: vec4f,
    blend_y: vec4f,
    continuous: bool,
) -> f32 {
    if (all(radii == vec4f(0.0))) {
        let extent = 0.5 * max(footprint, vec2f(1e-6));
        let covered = saturate((min(q + extent, half_size) - max(q - extent, -half_size)) / (2.0 * extent));
        return covered.x * covered.y;
    }
    if (continuous && any(radii != vec4f(radii.x))) {
        let a = uneven_corner(q, half_size, radii.x, vec2f(blend_x.x, blend_y.x), vec2f(-1.0, -1.0), footprint);
        let b = uneven_corner(q, half_size, radii.y, vec2f(blend_x.y, blend_y.y), vec2f(-1.0, 1.0), footprint);
        let c = uneven_corner(q, half_size, radii.z, vec2f(blend_x.z, blend_y.z), vec2f(1.0, 1.0), footprint);
        let d = uneven_corner(q, half_size, radii.w, vec2f(blend_x.w, blend_y.w), vec2f(1.0, -1.0), footprint);
        return min(min(a, b), min(c, d));
    }
    let corner = select(select(0u, 1u, q.y > 0.0), select(3u, 2u, q.y > 0.0), q.x > 0.0);
    let radius = radii[corner];
    let blend = vec2f(blend_x[corner], blend_y[corner]);
    var value: f32;
    if (continuous && radius > 0.0 && !all(blend >= vec2f(1.0))) {
        value = continuous_distance(q, half_size, radius, blend);
    } else {
        value = box_distance(q, half_size, radius);
    }
    return saturate(0.5 - value / max(fwidth(value), 1e-6));
}

fn clip_coverage(pixel: vec2f, first: u32, count: u32) -> f32 {
    var coverage = 1.0;
    for (var index = 0u; index < count; index += 1u) {
        let clip = clips[first + index];
        let q = vec2f(dot(clip.matrix.xz, pixel), dot(clip.matrix.yw, pixel)) + clip.offset;
        let footprint = abs(clip.matrix.xy) + abs(clip.matrix.zw);
        coverage *= rounded_coverage(
            q, footprint, clip.half_size, clip.radii, clip.blend_x, clip.blend_y, clip.continuous != 0u
        );
    }
    return coverage;
}
