// Drawing one surface into another, and the passes that prepare a surface.

@fragment
fn surface_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = window_pixel(position);
    var color = texel(source, pixel, surface.origin, surface.limits) * surface.color;
    if (surface.masking != 0u) {
        let mask = texel(second, pixel, surface.second_origin, surface.second_limits).a;
        color *= select(mask, 1.0 - mask, surface.masking == 2u);
    }
    return color * clip_coverage(pixel, surface.first_clip, surface.clip_count);
}

/// The part of a surface where no clip is near.
@fragment
fn surface_inside_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return texel(source, window_pixel(position), surface.origin, surface.limits) * surface.color;
}

/// `source` has fewer texels than the window has pixels, `second_origin` of them to a pixel.
fn enlarged(pixel: vec2f) -> vec4f {
    let at = clamp(pixel * surface.second_origin - surface.origin, surface.limits.xy + 0.5, surface.limits.zw - 0.5);
    return textureSampleLevel(source, linear_sampler, at / vec2f(textureDimensions(source)), 0.0) * surface.color;
}

@fragment
fn enlarged_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = window_pixel(position);
    return enlarged(pixel) * clip_coverage(pixel, surface.first_clip, surface.clip_count);
}

@fragment
fn enlarged_inside_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return enlarged(window_pixel(position));
}

/// `source` is what the window already shows, `second` decides where and how strongly its colours
/// are changed.
@fragment
fn backdrop_matrix_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = window_pixel(position);
    let backdrop = texel(source, pixel, surface.origin, surface.limits);
    let coverage = texel(second, pixel, surface.second_origin, surface.second_limits).a;
    return vibrant(backdrop, coverage) * surface.color *
        clip_coverage(pixel, surface.first_clip, surface.clip_count);
}

/// What another program shows below the window, which is `second_origin` large.
@fragment
fn below_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let at = window_pixel(position) / surface.second_origin;
    return vec4f(textureSampleLevel(source, linear_sampler, at, 0.0).rgb, 1.0);
}

/// The same from light into what the window holds. `color` has the candelas per square metre of the
/// window's white, and whether the picture is HDR10.
@fragment
fn light_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let coded = textureLoad(source, vec2i(position.xy), 0).rgb;
    let white = surface.color.x;
    var light = coded * 80.0 / white;
    if (surface.color.y > 0.0) {
        let power = pow(max(coded, vec3f(0.0)), vec3f(1.0 / 78.84375));
        let base = max(power - 0.8359375, vec3f(0.0)) / (18.8515625 - 18.6875 * power);
        let wide = pow(base, vec3f(1.0 / 0.1593017578125)) * 10000.0 / white;
        light = vec3f(
            dot(wide, vec3f(1.660491, -0.587641, -0.072850)),
            dot(wide, vec3f(-0.124550, 1.132900, -0.008349)),
            dot(wide, vec3f(-0.018151, -0.100579, 1.118730))
        );
    }
    light = max(light, vec3f(0.0));
    // What is brighter than white comes close to it.
    let peak = max(max(light.r, light.g), light.b);
    if (peak > 0.8) {
        light *= (0.8 + 0.2 * (peak - 0.8) / (peak - 0.6)) / peak;
    }
    let curved = 1.055 * pow(light, vec3f(1.0 / 2.4)) - 0.055;
    return vec4f(select(curved, light * 12.92, light <= vec3f(0.0031308)), 1.0);
}

struct Downsample {
    /// Texel of the source under a target pixel: `position * scale + offset`.
    scale: vec2f,
    offset: vec2f,
    /// Source texels that may be read: left, top, right, bottom.
    limits: vec4f,
    taps: array<vec4f, 4>,
    /// 1, 4 or 16.
    count: u32,
}

@group(0) @binding(4) var<storage, read> downsample: Downsample;

/// IPR's backdrop capture (BackdropCopy.wgsl, MIT, Copyright (c) 2026 ktiays).
@fragment
fn downsample_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let center = position.xy * downsample.scale + downsample.offset;
    let texel_size = 1.0 / vec2f(textureDimensions(source));
    let low = downsample.limits.xy + 0.5;
    let high = downsample.limits.zw - 0.5;
    if (downsample.count == 1u) {
        return textureSampleLevel(source, linear_sampler, clamp(center, low, high) * texel_size, 0.0);
    }
    var sum = vec4f(0.0);
    if (downsample.count == 4u) {
        for (var index = 0u; index < 4u; index += 1u) {
            let at = clamp(center + downsample.taps[index].xy, low, high);
            sum += textureSampleLevel(source, linear_sampler, at * texel_size, 0.0);
        }
        return 0.25 * sum;
    }
    for (var index = 0u; index < 16u; index += 1u) {
        let side = vec2f(select(1.0, -1.0, (index & 8u) != 0u), select(1.0, -1.0, (index & 4u) != 0u));
        let at = clamp(center + side * downsample.taps[index & 3u].xy, low, high);
        sum += textureSampleLevel(source, linear_sampler, at * texel_size, 0.0);
    }
    return sum / 16.0;
}

struct FieldBlur {
    /// One texel along the pass, in normalized units.
    step: vec2f,
    sigma: f32,
    /// Taps on each side.
    radius: i32,
}

@group(0) @binding(5) var<storage, read> field_blur: FieldBlur;

/// One axis of the Gaussian that melts a shape field: distance and gradient weighted by coverage.
@fragment
fn field_blur_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(source));
    let center = position.xy / size;
    let scale = -0.5 / (field_blur.sigma * field_blur.sigma);
    var sum = textureSampleLevel(source, linear_sampler, center, 0.0);
    var total = 1.0;
    // Two texels per tap, read between them where their weights balance.
    for (var index = 1; index <= field_blur.radius; index += 2) {
        let near = exp(f32(index * index) * scale);
        let far = exp(f32((index + 1) * (index + 1)) * scale);
        let weight = near + far;
        let at = (f32(index) + far / weight) * field_blur.step;
        sum += weight * (textureSampleLevel(source, linear_sampler, center + at, 0.0) +
            textureSampleLevel(source, linear_sampler, center - at, 0.0));
        total += 2.0 * weight;
    }
    return sum / total;
}

/// Turns a blurred field back into one: distances over coverage, gradients to unit length.
@fragment
fn field_resolve_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let value = textureLoad(source, vec2i(position.xy), 0);
    if (value.a < 0.5) {
        discard;
    }
    return vec4f(value.r / value.a, normalize(value.gb), 1.0);
}

struct GaussianBlur {
    /// Of the first texel of the source.
    origin: vec2f,
    size: vec2f,
    direction: vec2f,
    sigma: f32,
    /// Texels on each side.
    reach: i32,
    normalizes_edges: u32,
}

@group(0) @binding(6) var<storage, read> gaussian: GaussianBlur;

/// One axis of a Gaussian blur.
@fragment
fn gaussian_blur_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let center = floor(window_pixel(position) - gaussian.origin);
    let scale = -0.5 / (gaussian.sigma * gaussian.sigma);
    let dir = gaussian.direction;
    let reach = gaussian.reach;
    let lo = center - f32(reach) * dir;
    let hi = center + f32(reach) * dir;
    if (all(lo >= vec2f(0.0)) && all(hi < gaussian.size)) {
        let tex_size = vec2f(textureDimensions(source));
        let center_uv = (center + 0.5) / tex_size;
        let step_uv = dir / tex_size;
        var sum = textureLoad(source, vec2i(center), 0);
        var total = 1.0;
        for (var index = 1; index <= reach; index += 2) {
            let near = exp(f32(index * index) * scale);
            if (index + 1 <= reach) {
                let far = exp(f32((index + 1) * (index + 1)) * scale);
                let weight = near + far;
                let offset = (f32(index) + far / weight) * step_uv;
                sum += weight * (textureSampleLevel(source, linear_sampler, center_uv + offset, 0.0) +
                    textureSampleLevel(source, linear_sampler, center_uv - offset, 0.0));
                total += 2.0 * weight;
            } else {
                let offset = f32(index) * step_uv;
                sum += near * (textureSampleLevel(source, linear_sampler, center_uv + offset, 0.0) +
                    textureSampleLevel(source, linear_sampler, center_uv - offset, 0.0));
                total += 2.0 * near;
            }
        }
        return sum / total;
    }
    var sum = vec4f(0.0);
    var inside = 0.0;
    if (all(center >= vec2f(0.0)) && all(center < gaussian.size)) {
        sum = textureLoad(source, vec2i(center), 0);
        inside = 1.0;
    }
    var total = 1.0;
    for (var index = 1; index <= reach; index += 1) {
        let weight = exp(f32(index * index) * scale);
        total += 2.0 * weight;
        let pos_at = center + f32(index) * dir;
        if (all(pos_at >= vec2f(0.0)) && all(pos_at < gaussian.size)) {
            sum += weight * textureLoad(source, vec2i(pos_at), 0);
            inside += weight;
        }
        let neg_at = center - f32(index) * dir;
        if (all(neg_at >= vec2f(0.0)) && all(neg_at < gaussian.size)) {
            sum += weight * textureLoad(source, vec2i(neg_at), 0);
            inside += weight;
        }
    }
    return sum / select(total, max(inside, 1e-6), gaussian.normalizes_edges != 0u);
}
