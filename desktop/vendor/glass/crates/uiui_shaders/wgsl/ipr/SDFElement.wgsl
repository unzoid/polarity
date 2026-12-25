//
//  Created by ktiays on 2026/11/9.
//  Copyright (c) 2026 ktiays. All rights reserved.
//

// This port: fitted to the outline Core Animation draws on macOS 27, which it meets to a 10000th of the radius.
const kSDFCornerExpansion: f32 = 1.528665;
const kSDFCornerInset: f32 = kSDFCornerExpansion - 1.0;
const kSDFCornerInverseExpansion: f32 = 1.0 / kSDFCornerExpansion;
const kSDFCornerCircularOffset: f32 = 1.0 - kSDFCornerInverseExpansion;
const kSDFCornerBlendScale: f32 = 1.0 / kSDFCornerInset;
const kEmptyFieldDistance: f32 = 10000.0;

fn sdfCornerQuartic(t: f32) -> f32 {
    return (((-0.926735 * t + 3.157669) * t - 3.642645) * t + 1.268529) * t + 0.268474;
}

fn sdfCornerCircularRadius(u: vec2f) -> f32 {
    let circular = max(kSDFCornerExpansion * u - kSDFCornerInset, vec2f(0.0));
    return kSDFCornerInverseExpansion * length(circular) + kSDFCornerCircularOffset;
}

struct SDFFieldInput {
    atlasRectPx: vec4f,
    sampleRectPx: vec4f,
    frameMin: vec2f,
    frameMax: vec2f,
    elementMatrix: vec4f,
    elementOffset: vec2f,
    halfSize: vec2f,
    radii: vec4f,
    gradientMatrix: vec4f,
    blend: vec2f,
    ovalization: f32,
    perCorner: i32,
    inlined: i32,
    present: i32,
}

fn sdfCorner(p: vec2f, halfSize: vec2f, radius: f32, blend: vec2f) -> vec3f {
    let absRadius = abs(radius);
    let extent = absRadius * kSDFCornerExpansion;
    let inset = mix(extent, absRadius, max(blend.x, blend.y));
    let q = p - halfSize + inset;
    let d = p - halfSize + extent;
    var contourOffset: f32;
    if (min(d.x, d.y) <= 0.0) {
        let umax = max(0.0, max(d.x, d.y) / extent);
        let circular = max(umax, kSDFCornerCircularOffset);
        let axisBlend = select(blend.y, blend.x, d.y > 0.0);
        contourOffset = mix(umax, circular, axisBlend) - 1.0;
    } else {
        let u = d / extent;
        let magnitude = length(u);
        let hi = max(u.x, u.y);
        let lo = min(u.x, u.y);
        let t = select(0.0, saturate(lo / hi), hi > 0.0);
        let continuous = magnitude + 1.0 - 1.0 / (1.0 - t * t * saturate(magnitude) * sdfCornerQuartic(t));
        let circular = sdfCornerCircularRadius(u);
        let alongX = mix(continuous, circular, blend.x);
        let alongY = mix(continuous, circular, blend.y);
        let axisSign = select(-1.0, 1.0, u.y > u.x);
        contourOffset = mix(alongX, alongY, saturate(0.5 - axisSign + axisSign * t)) - 1.0;
    }

    let outside = max(vec2f(0.0), q);
    let squared = dot(outside, outside);
    var gradient = select(vec2f(0.0, 1.0), vec2f(1.0, 0.0), q.x > q.y);
    if (squared > 0.0) {
        let normal = outside / sqrt(squared);
        if (normal.x + normal.y > 0.0) {
            gradient = normal;
        }
    }
    let distance = min(max(q.x, q.y), 0.0) + extent * contourOffset;
    return vec3f(distance, gradient);
}

fn sdfBox(p: vec2f, halfSize: vec2f) -> vec3f {
    let q = abs(p) - halfSize;
    let signs = vec2f(select(-1.0, 1.0, p.x >= 0.0), select(-1.0, 1.0, p.y >= 0.0));
    let axis = select(vec2f(0.0, 1.0), vec2f(1.0, 0.0), q.x > q.y);
    return vec3f(max(q.x, q.y), axis * signs);
}

fn sdfPerCornerShape(p: vec2f, halfSize: vec2f, radii: vec4f) -> vec3f {
    let means = (vec4f(radii.x, radii.y, radii.w, radii.x) + vec4f(radii.y, radii.w, radii.z, radii.z)) * 0.5;
    let sides = select(
        vec4f(1.0),
        saturate((kSDFCornerExpansion + vec4f(halfSize, halfSize) / means) * kSDFCornerBlendScale),
        means < vec4f(0.0)
    );
    let quadrantSigns = array<vec2f, 4>(
        vec2f(1.0, 1.0),
        vec2f(-1.0, 1.0),
        vec2f(1.0, -1.0),
        vec2f(-1.0, -1.0)
    );
    let cornerBlends = array<vec2f, 4>(
        vec2f(sides.x, sides.w),
        vec2f(sides.x, sides.y),
        vec2f(sides.z, sides.w),
        vec2f(sides.z, sides.y)
    );
    var best = sdfCorner(p, halfSize, radii.x, cornerBlends[0]);
    for (var index = 1u; index < 4u; index += 1u) {
        let signVec = quadrantSigns[index];
        let candidate = sdfCorner(p * signVec, halfSize, radii[index], cornerBlends[index]);
        if (candidate.x > best.x) {
            best = vec3f(candidate.x, candidate.yz * signVec);
        }
    }
    return best;
}

fn sdfElementTexel(
    p: vec2f,
    halfSize: vec2f,
    radii: vec4f,
    blend: vec2f,
    perCorner: bool,
    ovalization: f32,
    gradientMatrix: vec4f,
    box: bool
) -> vec4f {
    var shape: vec3f;
    if (box) {
        shape = sdfBox(p, halfSize);
    } else if (!perCorner) {
        shape = sdfCorner(abs(p), halfSize, radii.x, blend);
        shape = vec3f(shape.x, shape.yz * vec2f(select(-1.0, 1.0, p.x >= 0.0), select(-1.0, 1.0, p.y >= 0.0)));
    } else {
        shape = sdfPerCornerShape(p, halfSize, radii);
    }
    var normalized = shape.yz;
    if (ovalization != 0.0) {
        let ellipse = vec2f(p.x, halfSize.x * p.y / halfSize.y);
        let ellipseSquared = dot(ellipse, ellipse);
        let radial = select(shape.yz, ellipse / sqrt(ellipseSquared), ellipseSquared > 0.0);
        let mixed = mix(shape.yz, radial, ovalization);
        normalized = mixed / sqrt(dot(mixed, mixed));
    }
    let gradient = vec2f(dot(normalized, gradientMatrix.xy), dot(normalized, gradientMatrix.zw));
    return vec4f(shape.x, gradient, 1.0);
}

fn sdfUnion(source: vec4f, destination: vec4f, smoothness: f32) -> vec4f {
    let a = source;
    let b = select(destination, vec4f(kEmptyFieldDistance, 0.0, 0.0, 0.0), destination.w == 0.0);
    let width = saturate(0.5 - 0.5 * dot(a.yz, b.yz)) * smoothness;
    let t = saturate(((b.x - a.x) * 0.5) / width + 0.5);
    let correction = width * t * (1.0 - t);
    let distance = mix(b.x, a.x, t) - correction;
    return vec4f(distance, mix(b.yz, a.yz, t), 1.0);
}

fn sdfSubtraction(source: vec4f, destination: vec4f, smoothness: f32) -> vec4f {
    let a = source;
    let b = select(destination, vec4f(kEmptyFieldDistance, 0.0, 0.0, 0.0), destination.w == 0.0);
    let width = (0.5 * dot(a.yz, b.yz) + 0.5) * smoothness;
    let t = saturate(((b.x + a.x) * 0.5) / width + 0.5);
    let correction = (1.0 - t) * t * width;
    let distance = mix(-a.x, b.x, t) + correction;
    return vec4f(distance, mix(-a.yz, b.yz, t), 1.0);
}

fn sdfFieldTexel(field: SDFFieldInput, surface: texture_2d<f32>, fieldSampler: sampler, pixel: vec2f) -> vec4f {
    if (field.inlined != 0) {
        let p = vec2f(dot(field.elementMatrix.xz, pixel), dot(field.elementMatrix.yw, pixel)) + field.elementOffset;
        return sdfElementTexel(
            p,
            field.halfSize,
            field.radii,
            field.blend,
            field.perCorner != 0,
            field.ovalization,
            field.gradientMatrix,
            false
        );
    }
    let position = mix(field.atlasRectPx.xy, field.atlasRectPx.zw, (pixel - field.frameMin) / (field.frameMax - field.frameMin));
    let size = vec2f(textureDimensions(surface));
    let clamped = clamp(position, field.sampleRectPx.xy + 0.5, field.sampleRectPx.zw - 0.5);
    return textureSample(surface, fieldSampler, clamped / size);
}
