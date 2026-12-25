// The quad a finished surface is drawn with, shared by the programs that read one.

struct Surface {
    /// Window pixels the quad covers: left, top, right, bottom.
    rect: vec4f,
    /// The window pixel at the first texel of the source and of the second texture.
    origin: vec2f,
    second_origin: vec2f,
    /// Texels the source and the second texture may be read at: left, top, right, bottom.
    limits: vec4f,
    second_limits: vec4f,
    /// Multiplies the result.
    color: vec4f,
    /// Rows of a colour matrix over straight colours, and what it adds.
    red: vec4f,
    green: vec4f,
    blue: vec4f,
    alpha: vec4f,
    bias: vec4f,
    /// Largest channel a colour matrix may return, zero for no limit.
    clamp_limit: f32,
    preserves_hue: u32,
    first_clip: u32,
    clip_count: u32,
    /// 0: the second texture is not read, 1: its alpha masks, 2: its complement masks.
    masking: u32,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var second: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> surface: Surface;

@vertex
fn surface_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32(index & 1u), f32((index >> 1u) & 1u));
    return target_position(mix(surface.rect.xy, surface.rect.zw, corner));
}

/// The texel of a surface at a window pixel, or nothing outside of what was drawn.
fn texel(image: texture_2d<f32>, pixel: vec2f, origin: vec2f, limits: vec4f) -> vec4f {
    let position = pixel - origin;
    if (any(position < limits.xy) || any(position >= limits.zw)) {
        return vec4f(0.0);
    }
    return textureLoad(image, vec2i(position), 0);
}

/// IPR's vibrant colour matrix (Filters.wgsl, MIT, Copyright (c) 2026 ktiays): the backdrop through
/// a matrix, as strong as `coverage`.
fn vibrant(backdrop: vec4f, coverage: f32) -> vec4f {
    let straight = vec4f(backdrop.rgb / max(backdrop.a, 1e-6), backdrop.a);
    let mapped = vec4f(
        dot(surface.red, straight),
        dot(surface.green, straight),
        dot(surface.blue, straight),
        dot(surface.alpha, straight)
    ) + surface.bias;
    let alpha = saturate(mapped.a);
    var rgb = mapped.rgb;
    if (surface.clamp_limit > 0.0) {
        if (surface.preserves_hue != 0u) {
            let peak = max(max(rgb.x, rgb.y), rgb.z);
            rgb *= select(1.0, surface.clamp_limit / peak, peak > surface.clamp_limit);
        } else {
            rgb = clamp(rgb, vec3f(-0.75), vec3f(surface.clamp_limit));
        }
    }
    return vec4f(rgb * alpha, alpha) * coverage;
}
