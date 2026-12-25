//
//  Created by ktiays on 2026/11/9.
//  Copyright (c) 2026 ktiays. All rights reserved.
//

struct SDFElementVertex {
    position: vec2f,
    coordinate: vec2f,
}

struct SDFElementUniforms {
    radii: vec4f,
    gradientMatrix: vec4f,
    halfSize: vec2f,
    blend: vec2f,
    targetSize: vec2f,
    ovalization: f32,
    smoothness: f32,
    perCorner: i32,
    box: i32,
}

@group(0) @binding(0) var<storage, read> elementVertices: array<SDFElementVertex>;
@group(0) @binding(1) var<storage, read> element: SDFElementUniforms;
@group(0) @binding(2) var destination: texture_2d<f32>;

struct SDFElementOut {
    @builtin(position) position: vec4f,
    @location(0) coordinate: vec2f,
}

@vertex
fn sdfElementVertex(@builtin(vertex_index) index: u32) -> SDFElementOut {
    let v = elementVertices[index];
    var out: SDFElementOut;
    out.position = vec4f(v.position.x / element.targetSize.x * 2.0 - 1.0, 1.0 - v.position.y / element.targetSize.y * 2.0, 0.0, 1.0);
    out.coordinate = v.coordinate;
    return out;
}

fn elementTexel(in: SDFElementOut) -> vec4f {
    return sdfElementTexel(
        in.coordinate,
        element.halfSize,
        element.radii,
        element.blend,
        element.perCorner != 0,
        element.ovalization,
        element.gradientMatrix,
        element.box != 0
    );
}

@fragment
fn sdfElementWriteFragment(in: SDFElementOut) -> @location(0) vec4f {
    return elementTexel(in);
}

@fragment
fn sdfElementUnionTextureFragment(in: SDFElementOut) -> @location(0) vec4f {
    return sdfUnion(elementTexel(in), textureLoad(destination, vec2u(in.position.xy), 0), element.smoothness);
}

@fragment
fn sdfElementSubtractionTextureFragment(in: SDFElementOut) -> @location(0) vec4f {
    return sdfSubtraction(elementTexel(in), textureLoad(destination, vec2u(in.position.xy), 0), element.smoothness);
}

// MARK: - SDF effects

@group(0) @binding(3) var surface: texture_2d<f32>;
@group(0) @binding(4) var fieldSampler: sampler;
@group(0) @binding(5) var<storage, read> glassDisplacement: SDFGlassDisplacementUniforms;
@group(0) @binding(6) var<storage, read> keyFillHighlight: SDFKeyFillHighlightUniforms;
@group(0) @binding(7) var<storage, read> diffuseKeyFillHighlight: SDFDiffuseKeyFillHighlightUniforms;
@group(0) @binding(8) var<storage, read> visualization: SDFVisualizationUniforms;

@vertex
fn sdfEffectVertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32(index & 1u), f32((index >> 1u) & 1u));
    return vec4f(corner * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn sdfGlassDisplacementFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let u = glassDisplacement;
    return sdfGlassDisplacementColor(effectTexel(u.field, surface, fieldSampler, position.xy), u);
}

@fragment
fn sdfKeyFillHighlightFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let u = keyFillHighlight;
    return sdfKeyFillHighlightColor(effectTexel(u.field, surface, fieldSampler, position.xy), u);
}

@fragment
fn sdfDiffuseKeyFillHighlightFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let u = diffuseKeyFillHighlight;
    return sdfDiffuseKeyFillHighlightColor(effectTexel(u.field, surface, fieldSampler, position.xy), u);
}

@fragment
fn sdfVisualizationFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let u = visualization;
    return sdfVisualizationColor(effectTexel(u.field, surface, fieldSampler, position.xy), u);
}
