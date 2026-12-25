// The rim light of glass: IPR's key and fill lights over a shape field, brightening what the window
// already shows. One draw instead of a pass for the light and one for its colour matrix.

@group(0) @binding(4) var<storage, read> light: SDFDiffuseKeyFillHighlightUniforms;
@group(0) @binding(5) var field_texture: texture_2d<f32>;

/// Where an edge faces the light, the sharp and the diffuse light add up to more than one. Apple's glass goes
/// that far, and without it the outermost line of the edge is a fifth too dim.
fn highlight_at(pixel: vec2f) -> vec4f {
    let field = effectTexel(light.field, field_texture, linear_sampler, pixel);
    return max(sdfDiffuseKeyFillHighlightColor(field, light), vec4f(0.0));
}

fn highlight(pixel: vec2f) -> vec4f {
    if (light.field.present == 0) {
        return vec4f(0.0);
    }
    if (light.field.inlined != 0 && light.normalizesDistance == 0) {
        let f = light.field;
        let m = f.elementMatrix;
        let deltaMax = 0.5 * (abs(m.x) + abs(m.z) + abs(m.y) + abs(m.w));
        let p = vec2f(dot(m.xz, pixel), dot(m.yw, pixel)) + f.elementOffset;
        let d = sdfElementTexel(p, f.halfSize, f.radii, f.blend, f.perCorner != 0, f.ovalization, f.gradientMatrix, false).x;
        let depth = -(d + light.effectOffset);
        let maxHeight = max(light.key.x, light.diffuseKey.x);
        if (depth < kHighlightDepthCutoff - deltaMax || depth > maxHeight + 1.0 + deltaMax) {
            return vec4f(0.0);
        }
    }
    return 0.25 * (highlight_at(pixel + kFine0) + highlight_at(pixel + kFine1) + highlight_at(pixel + kFine2) +
        highlight_at(pixel + kFine3));
}

@fragment
fn highlight_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = window_pixel(position);
    let clipped = clip_coverage(pixel, surface.first_clip, surface.clip_count);
    let coverage = highlight(pixel).a;
    if (coverage <= 0.0 || clipped <= 0.0) {
        return vec4f(0.0);
    }
    let backdrop = texel(source, pixel, surface.origin, surface.limits);
    var lit = vibrant(backdrop, min(coverage, 1.0));
    if (coverage > 1.0) {
        // Further along the way from what is there to its lit colour.
        lit += (coverage - 1.0) * vec4f(lit.rgb - backdrop.rgb, 0.0);
    }
    return lit * surface.color * clipped;
}

/// The same light by itself, for layers that lay it over what is there.
@fragment
fn light_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = window_pixel(position);
    let clipped = clip_coverage(pixel, surface.first_clip, surface.clip_count);
    let lit = saturate(highlight(pixel));
    return lit * surface.color * clipped;
}
