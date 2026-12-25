//
//  Created by ktiays on 2026/11/9.
//  Copyright (c) 2026 ktiays. All rights reserved.
//

// Rounded clip coverage shared by modules that draw clipped sources.
// A module assembling this file binds its clip storage buffer at group 0, binding 0.
diagnostic(off, derivative_uniformity);

const kClipCornerExpansion: f32 = 1.516390;
const kClipCornerInset: f32 = kClipCornerExpansion - 1.0;
const kClipCornerInverseExpansion: f32 = 1.0 / kClipCornerExpansion;
const kClipCornerCircularOffset: f32 = 1.0 - kClipCornerInverseExpansion;

struct RoundedClip {
    bounds: vec4f,
    radii: vec4f,
    blendX: vec4f,
    blendY: vec4f,
    maskRegions: array<vec4f, 4>,
    continuous: u32,
    maskRegionCount: u32,
    scale: vec2f,
}

@group(0) @binding(0) var<storage, read> clips: array<RoundedClip>;

fn clipCornerQuartic(t: f32) -> f32 {
    return (((-0.5398552 * t + 1.8142069) * t - 1.9336953) * t + 0.3369532) * t + 0.4460091;
}

fn clipCornerCircularRadius(u: vec2f) -> f32 {
    let circular = max(kClipCornerExpansion * u - kClipCornerInset, vec2f(0.0));
    return kClipCornerInverseExpansion * length(circular) + kClipCornerCircularOffset;
}

fn clipCornerCircularSignedOffset(u: vec2f) -> f32 {
    let circular = max(kClipCornerExpansion * u - kClipCornerInset, vec2f(0.0));
    return kClipCornerInverseExpansion * (length(circular) - 1.0);
}

fn boxDistance(p: vec2f, halfSize: vec2f, radii: vec4f) -> f32 {
    let sideRadii = select(radii.xy, radii.wz, p.x > 0.0);
    let cornerRadius = select(sideRadii.x, sideRadii.y, p.y > 0.0);
    let q = abs(p) - (halfSize - cornerRadius);
    let interior = max(q.x, q.y);
    let outside = max(q, vec2f(0.0));
    return select(interior, length(outside), interior > 0.0) - cornerRadius;
}

fn continuousBoxValue(p: vec2f, halfSize: vec2f, radius: f32, blend: vec2f) -> f32 {
    let expandedRadius = kClipCornerExpansion * radius;
    let q = abs(p) - halfSize + expandedRadius;
    if (min(q.x, q.y) <= 0.0) {
        return max(q.x, q.y) - expandedRadius;
    }
    let u = q / expandedRadius;
    let t = min(u.x, u.y) / max(u.x, u.y);
    var value = length(u) - 1.0 / (1.0 - t * t * clipCornerQuartic(t));
    let axisWeight = select(blend.y, blend.x, u.y > u.x);
    if (axisWeight > 0.0) {
        value = mix(value, clipCornerCircularSignedOffset(u), axisWeight);
    }
    return expandedRadius * value;
}

fn unevenCornerCoverage(q: vec2f, clip: RoundedClip, corner: u32, signVec: vec2f, pixelFootprint: vec2f) -> f32 {
    let expandedRadius = kClipCornerExpansion * max(vec2f(clip.radii[corner]), 0.5 * pixelFootprint);
    let u = max((signVec * q - clip.bounds.zw + expandedRadius) / expandedRadius, vec2f(0.0));
    let largest = max(u.x, u.y);
    let tau = select(0.0, saturate(min(u.x, u.y) / largest), largest > 0.0);
    let continuous = (length(u) + 1.0) - 1.0 / (1.0 - tau * tau * clipCornerQuartic(tau));
    let circular = clipCornerCircularRadius(u);
    let axisWeight = select(clip.blendY[corner], clip.blendX[corner], u.y > u.x);
    let signedField = mix(continuous, circular, axisWeight) - 1.0;
    let footprint = max(fwidth(signedField + 1.0), 1e-4);
    return saturate(0.5 - signedField / footprint);
}

fn unevenContinuousCoverage(q: vec2f, clip: RoundedClip) -> f32 {
    let pixelFootprint = fwidth(q);
    var coverage = unevenCornerCoverage(q, clip, 0u, vec2f(-1.0, -1.0), pixelFootprint);
    coverage = min(coverage, unevenCornerCoverage(q, clip, 1u, vec2f(-1.0, 1.0), pixelFootprint));
    coverage = min(coverage, unevenCornerCoverage(q, clip, 2u, vec2f(1.0, 1.0), pixelFootprint));
    coverage = min(coverage, unevenCornerCoverage(q, clip, 3u, vec2f(1.0, -1.0), pixelFootprint));
    return coverage;
}

fn insideMaskRegion(q: vec2f, clip: RoundedClip) -> bool {
    for (var index = 0u; index < clip.maskRegionCount; index += 1u) {
        let region = clip.maskRegions[index];
        if (all(q >= region.xy) && all(q < region.zw)) {
            return true;
        }
    }
    return false;
}

fn roundedClipTerm(p: vec2f, clip: RoundedClip, allowsContinuous: bool) -> f32 {
    let q = (p - clip.bounds.xy) * clip.scale;
    if (allowsContinuous && clip.continuous != 0u && any(clip.radii != vec4f(clip.radii.x))) {
        let coverage = unevenContinuousCoverage(q, clip);
        if (insideMaskRegion(q, clip)) {
            return 1.0;
        }
        return coverage;
    }
    let corner = select(select(0u, 1u, q.y > 0.0), select(3u, 2u, q.y > 0.0), q.x > 0.0);
    let radius = clip.radii[corner];
    let blend = vec2f(clip.blendX[corner], clip.blendY[corner]);
    let continuous = allowsContinuous && clip.continuous != 0u && radius > 0.0 && !all(blend >= vec2f(1.0));
    var value: f32;
    if (continuous) {
        value = continuousBoxValue(q, clip.bounds.zw, radius, blend);
    } else {
        value = boxDistance(q, clip.bounds.zw, vec4f(radius));
    }
    let footprint = max(fwidth(value), 1e-6);
    if (insideMaskRegion(q, clip)) {
        return 1.0;
    }
    return saturate(0.5 - value / footprint);
}

fn roundedClipCoverage(p: vec2f, offset: u32, count: u32) -> f32 {
    var coverage = 1.0;
    for (var index = 0u; index < count; index += 1u) {
        coverage *= roundedClipTerm(p, clips[offset + index], true);
    }
    return coverage;
}
