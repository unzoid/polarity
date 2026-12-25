//
//  Created by ktiays on 2026/11/9.
//  Copyright (c) 2026 ktiays. All rights reserved.
//

const kAnalyticCornerExpansion: f32 = 1.516390;
const kAnalyticCornerInset: f32 = kAnalyticCornerExpansion - 1.0;
const kAnalyticCornerInverseExpansion: f32 = 1.0 / kAnalyticCornerExpansion;
const kAnalyticCornerCircularOffset: f32 = 1.0 - kAnalyticCornerInverseExpansion;

fn analyticCornerQuartic(t: f32) -> f32 {
    return (((-0.5398552 * t + 1.8142069) * t - 1.9336953) * t + 0.3369532) * t + 0.4460091;
}

fn analyticCornerCircularRadius(u: vec2f) -> f32 {
    let circular = max(kAnalyticCornerExpansion * u - kAnalyticCornerInset, vec2f(0.0));
    return kAnalyticCornerInverseExpansion * length(circular) + kAnalyticCornerCircularOffset;
}

fn circleImageCoverage(uv: vec2f) -> f32 {
    let radius = length(uv);
    return saturate((1.0 - radius) / max(fwidth(radius), 1e-4) + 0.5);
}

fn supercircleImageCoverage(uv: vec2f, blend: vec2f) -> f32 {
    let p = abs(uv);
    let largest = max(p.x, p.y);
    let t = select(0.0, saturate(min(p.x, p.y) / largest), largest > 0.0);
    let continuous = length(p) + 1.0 - 1.0 / (1.0 - t * t * analyticCornerQuartic(t));
    let circular = analyticCornerCircularRadius(p);
    let axisWeight = select(blend.y, blend.x, p.y > p.x);
    let signedField = mix(continuous, circular, axisWeight) - 1.0;
    let footprint = max(fwidth(signedField + 1.0), 1e-4);
    return saturate(0.5 - signedField / footprint);
}
