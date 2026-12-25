//
//  Created by ktiays on 2026/11/9.
//  Copyright (c) 2026 ktiays. All rights reserved.
//

// Full-screen filter passes assembled after Sampling.wgsl, AnalyticImage.wgsl, and ColorOperation.wgsl.

struct InputRegion {
    atlasRect: vec4f,
    sampleRect: vec4f,
    frameMin: vec2f,
    frameMax: vec2f,
}

@group(0) @binding(0) var input: texture_2d<f32>;
@group(0) @binding(1) var secondary: texture_2d<f32>;
@group(0) @binding(2) var inputSampler: sampler;

@vertex
fn filterVertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32(index & 1u), f32((index >> 1u) & 1u));
    return vec4f(corner * 2.0 - 1.0, 0.0, 1.0);
}

fn inputLocal(region: InputRegion, position: vec2f) -> vec2f {
    return (position - region.frameMin) / (region.frameMax - region.frameMin);
}

fn inputUV(region: InputRegion, local: vec2f, textureSize: vec2f) -> vec2f {
    return clampUVToSampleRect(mix(region.atlasRect.xy, region.atlasRect.zw, local), region.sampleRect, textureSize);
}

fn sampleInput(region: InputRegion, position: vec2f) -> vec4f {
    let local = inputLocal(region, position);
    let size = vec2f(textureDimensions(input));
    let color = textureSampleLevel(input, inputSampler, inputUV(region, clamp(local, vec2f(0.0), vec2f(1.0)), size), 0.0);
    return select(vec4f(0.0), color, all(local >= vec2f(0.0)) && all(local < vec2f(1.0)));
}

// MARK: Color matrix node

struct ColorMatrixParameters {
    input: InputRegion,
    columns: array<vec4f, 5>,
    color: vec4f,
    operation: u32,
}

@group(0) @binding(3) var<storage, read> colorMatrix: ColorMatrixParameters;

@fragment
fn colorMatrixFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let color = sampleInput(colorMatrix.input, position.xy);
    return colorOperation(color, colorMatrix.columns, colorMatrix.operation) * colorMatrix.color;
}

// MARK: Opacity pair

struct OpacityPairParameters {
    input: InputRegion,
    amount: f32,
    transparentAmount: f32,
}

@group(0) @binding(4) var<storage, read> opacityPair: OpacityPairParameters;

@fragment
fn opacityPairFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let color = sampleInput(opacityPair.input, position.xy);
    if (opacityPair.amount > opacityPair.transparentAmount) {
        return vec4f(0.0);
    }
    return color * ((1.0 - opacityPair.amount) / (1.0 - opacityPair.amount * color.a));
}

// MARK: Alpha threshold

struct AlphaThresholdParameters {
    input: InputRegion,
    color: vec4f,
    amount: f32,
}

@group(0) @binding(5) var<storage, read> alphaThreshold: AlphaThresholdParameters;

fn thresholdEdgeAbove(p: f32, q: f32, amount: f32) -> f32 {
    let hi = max(p, q);
    let lo = min(p, q);
    if (hi == lo) {
        return select(0.0, 1.0, hi > amount);
    }
    return saturate((hi - amount) / (hi - lo));
}

fn thresholdCoverage(topLeft: f32, topRight: f32, bottomLeft: f32, bottomRight: f32, amount: f32) -> f32 {
    let aboveTL = topLeft > amount;
    let aboveTR = topRight > amount;
    let aboveBL = bottomLeft > amount;
    let aboveBR = bottomRight > amount;
    let count = i32(aboveTL) + i32(aboveTR) + i32(aboveBL) + i32(aboveBR);
    if (count == 0) {
        return 0.0;
    }
    if (count == 4) {
        return 1.0;
    }
    let top = thresholdEdgeAbove(topLeft, topRight, amount);
    let bottom = thresholdEdgeAbove(bottomLeft, bottomRight, amount);
    let left = thresholdEdgeAbove(topLeft, bottomLeft, amount);
    let right = thresholdEdgeAbove(topRight, bottomRight, amount);
    if (count == 1) {
        if (aboveTL) {
            return 0.5 * top * left;
        }
        if (aboveTR) {
            return 0.5 * top * right;
        }
        if (aboveBL) {
            return 0.5 * left * bottom;
        }
        return 0.5 * right * bottom;
    }
    if (count == 3) {
        if (!aboveTL) {
            return 1.0 - 0.5 * (1.0 - top) * (1.0 - left);
        }
        if (!aboveTR) {
            return 1.0 - 0.5 * (1.0 - top) * (1.0 - right);
        }
        if (!aboveBL) {
            return 1.0 - 0.5 * (1.0 - left) * (1.0 - bottom);
        }
        return 1.0 - 0.5 * (1.0 - right) * (1.0 - bottom);
    }
    if (aboveTL == aboveTR) {
        return 0.5 * (left + right);
    }
    if (aboveTL == aboveBL) {
        return 0.5 * (top + bottom);
    }
    return 0.5;
}

@fragment
fn alphaThresholdFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let region = alphaThreshold.input;
    let frameSize = region.frameMax - region.frameMin;
    let local = (position.xy - region.frameMin) / frameSize;
    if (any(local < vec2f(0.0)) || any(local >= vec2f(1.0))) {
        return vec4f(0.0);
    }
    let size = vec2f(textureDimensions(input));
    let pixel = floor(position.xy);
    var alpha: array<f32, 4>;
    for (var corner = 0u; corner < 4u; corner += 1u) {
        let cornerPosition = pixel + vec2f(f32(corner & 1u), f32(corner >> 1u));
        let cornerLocal = (cornerPosition - region.frameMin) / frameSize;
        let uv = mix(region.atlasRect.xy, region.atlasRect.zw, clamp(cornerLocal, vec2f(0.0), vec2f(1.0)));
        alpha[corner] = textureSampleLevel(input, inputSampler, clampUVToSampleRect(uv, region.sampleRect, size), 0.0).a;
    }
    return alphaThreshold.color * thresholdCoverage(alpha[0], alpha[1], alpha[2], alpha[3], alphaThreshold.amount);
}

// MARK: Alpha smooth threshold

struct AlphaSmoothThresholdParameters {
    input: InputRegion,
    color: vec4f,
    start: f32,
    inverseRange: f32,
    amount: f32,
}

@group(0) @binding(6) var<storage, read> smoothThreshold: AlphaSmoothThresholdParameters;

fn smoothThresholdBias(x: f32, k: f32) -> f32 {
    return x / (k * (1.0 - x) + 1.0);
}

fn smoothThresholdGain(t: f32, amount: f32) -> f32 {
    if (amount <= 0.0) {
        return select(0.0, 1.0, t > 0.5);
    }
    if (amount >= 1.0) {
        return select(0.0, 0.5, t > 0.0 && t < 1.0);
    }
    let k = 1.0 / amount - 2.0;
    if (t < 0.5) {
        return 0.5 * smoothThresholdBias(2.0 * t, k);
    }
    return 1.0 - 0.5 * smoothThresholdBias(2.0 - 2.0 * t, k);
}

@fragment
fn alphaSmoothThresholdFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let alpha = sampleInput(smoothThreshold.input, position.xy).a;
    let t = saturate((alpha - smoothThreshold.start) * smoothThreshold.inverseRange);
    return smoothThreshold.color * smoothThresholdGain(t, smoothThreshold.amount);
}

// MARK: Displacement map

struct DisplacementParameters {
    input: InputRegion,
    mapAtlasRect: vec4f,
    mapSampleRect: vec4f,
    mapFrameMin: vec2f,
    mapFrameMax: vec2f,
    amount: vec2f,
    hasMap: i32,
}

@group(0) @binding(7) var<storage, read> displacement: DisplacementParameters;

fn finiteValue(value: f32) -> bool {
    return (bitcast<u32>(value) & 0x7f800000u) != 0x7f800000u;
}

@fragment
fn displacementMapFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let p = position.xy;
    if (displacement.hasMap == 0 || any(p < displacement.mapFrameMin) || any(p >= displacement.mapFrameMax)) {
        return vec4f(0.0);
    }
    let mapLocal = (p - displacement.mapFrameMin) / (displacement.mapFrameMax - displacement.mapFrameMin);
    let mapUV = clampUVToSampleRect(
        mix(displacement.mapAtlasRect.xy, displacement.mapAtlasRect.zw, mapLocal),
        displacement.mapSampleRect,
        vec2f(textureDimensions(secondary))
    );
    let vector = textureSampleLevel(secondary, inputSampler, mapUV, 0.0);
    if (!(finiteValue(vector.r) && finiteValue(vector.g) && finiteValue(vector.b)) || vector.b < 1.0 / 255.0) {
        return vec4f(0.0);
    }
    let samplePosition = p + displacement.amount * clamp(vector.rg, vec2f(-1.0), vec2f(1.0));
    let size = vec2f(textureDimensions(input));
    let uv = inputUV(displacement.input, inputLocal(displacement.input, samplePosition), size);
    return textureSampleLevel(input, inputSampler, uv, 0.0) * saturate(vector.b);
}

// MARK: Vibrant color matrix

struct VibrantParameters {
    input: InputRegion,
    coverageAtlasRect: vec4f,
    coverageSampleRect: vec4f,
    coverageFrameMin: vec2f,
    coverageFrameMax: vec2f,
    red: vec4f,
    green: vec4f,
    blue: vec4f,
    alpha: vec4f,
    bias: vec4f,
    clampLimit: f32,
    preservesHue: i32,
    hasCoverage: i32,
}

@group(0) @binding(8) var<storage, read> vibrant: VibrantParameters;

@fragment
fn vibrantColorMatrixFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let divisionFloor = 1e-6;
    let d = sampleInput(vibrant.input, position.xy);
    let source = vec4f(d.rgb / max(d.a, divisionFloor), d.a);
    let mapped = vec4f(
        dot(vibrant.red, source),
        dot(vibrant.green, source),
        dot(vibrant.blue, source),
        dot(vibrant.alpha, source)
    ) + vibrant.bias;
    let alpha = saturate(mapped.a);
    var sourceAlpha = 1.0;
    if (vibrant.hasCoverage != 0) {
        let local = (position.xy - vibrant.coverageFrameMin) / (vibrant.coverageFrameMax - vibrant.coverageFrameMin);
        let inside = all(local >= vec2f(0.0)) && all(local < vec2f(1.0));
        let uv = mix(vibrant.coverageAtlasRect.xy, vibrant.coverageAtlasRect.zw, clamp(local, vec2f(0.0), vec2f(1.0)));
        let coverage = textureSampleLevel(
            secondary,
            inputSampler,
            clampUVToSampleRect(uv, vibrant.coverageSampleRect, vec2f(textureDimensions(secondary))),
            0.0
        ).a;
        sourceAlpha = select(0.0, coverage, inside);
    }
    var r = vec4f(mapped.rgb * alpha, alpha) * sourceAlpha;
    if (vibrant.clampLimit > 0.0) {
        var rgb = r.rgb / max(r.a, divisionFloor);
        if (vibrant.preservesHue != 0) {
            let peak = max(max(rgb.x, rgb.y), rgb.z);
            if (peak > vibrant.clampLimit) {
                rgb *= vibrant.clampLimit / peak;
            }
        } else {
            rgb = clamp(rgb, vec3f(-0.75), vec3f(vibrant.clampLimit));
        }
        r = vec4f(rgb * r.a, r.a);
    }
    return r;
}

// MARK: Luminance curve map

struct LuminanceCurveMapParameters {
    input: InputRegion,
    coefficients: vec4f,
    amount: f32,
}

@group(0) @binding(9) var<storage, read> luminanceCurveMap: LuminanceCurveMapParameters;

fn applyLuminanceCurve(c: vec4f, coefficients: vec4f, amount: f32) -> vec4f {
    let divisionFloor = 1e-6;
    var rgb = c.rgb / max(c.a, divisionFloor);
    let luma = saturate(dot(rgb, vec3f(0.2126, 0.7152, 0.0722)));
    let mapped = saturate(((luma * coefficients.x + coefficients.y) * luma + coefficients.z) * luma + coefficients.w);
    rgb = mix(rgb, vec3f(mapped), vec3f(amount));
    return vec4f(rgb * c.a, c.a);
}

@fragment
fn luminanceCurveMapFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return applyLuminanceCurve(
        sampleInput(luminanceCurveMap.input, position.xy),
        luminanceCurveMap.coefficients,
        luminanceCurveMap.amount
    );
}

struct LuminanceCurveColorMatrixParameters {
    curve: LuminanceCurveMapParameters,
    columns: array<vec4f, 5>,
    color: vec4f,
    operation: u32,
    outputScale: vec2f,
}
@group(0) @binding(12) var<storage, read> curveMatrix: LuminanceCurveColorMatrixParameters;

@vertex
fn luminanceCurveColorMatrixVertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32(index & 1u), 1.0 - f32((index >> 1u) & 1u));
    return vec4f(vec2f(-1.0, 1.0) + vec2f(2.0, -2.0) * corner * curveMatrix.outputScale, 0.0, 1.0);
}

@fragment
fn luminanceCurveColorMatrixFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let curve = curveMatrix.curve;
    let value = applyLuminanceCurve(sampleInput(curve.input, position.xy), curve.coefficients, curve.amount);
    return colorOperation(saturate(value), curveMatrix.columns, curveMatrix.operation) * curveMatrix.color;
}

// MARK: Chromatic aberration

struct ChromaticAberrationParameters {
    input: InputRegion,
    bounds: vec4f,
    domain: vec4f,
    redOffset: vec2f,
    greenOffset: vec2f,
    blueOffset: vec2f,
    extendsEdges: i32,
}

@group(0) @binding(10) var<storage, read> aberration: ChromaticAberrationParameters;

fn sampleShiftedChannel(position: vec2f, offset: vec2f) -> vec4f {
    var readPosition = position - offset;
    let low = aberration.bounds.xy + vec2f(0.5);
    let high = aberration.bounds.zw - vec2f(0.5);
    let inside = aberration.extendsEdges != 0 || (all(readPosition >= low) && all(readPosition <= high));
    if (!inside) {
        return vec4f(0.0);
    }
    if (aberration.extendsEdges != 0) {
        readPosition = clamp(readPosition, low, high);
    }
    let size = vec2f(textureDimensions(input));
    let sampleColor = textureSampleLevel(
        input,
        inputSampler,
        inputUV(aberration.input, inputLocal(aberration.input, readPosition), size),
        0.0
    );
    return vec4f(sampleColor.rgb / max(sampleColor.a, 1e-6), sampleColor.a);
}

@fragment
fn chromaticAberrationFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let boundsMin = aberration.bounds.xy;
    let boundsMax = aberration.bounds.zw;
    let low = min(min(aberration.redOffset, aberration.greenOffset), min(aberration.blueOffset, vec2f(0.0)));
    let high = max(max(aberration.redOffset, aberration.greenOffset), max(aberration.blueOffset, vec2f(0.0)));
    if (any(boundsMax <= boundsMin) || any(position.xy < boundsMin + low) || any(position.xy >= boundsMax + high) ||
        any(position.xy < aberration.domain.xy) || any(position.xy >= aberration.domain.zw)) {
        return vec4f(0.0);
    }
    let redSample = sampleShiftedChannel(position.xy, aberration.redOffset);
    let greenSample = sampleShiftedChannel(position.xy, aberration.greenOffset);
    let blueSample = sampleShiftedChannel(position.xy, aberration.blueOffset);
    let alpha = (redSample.a + greenSample.a + blueSample.a) * (1.0 / 3.0);
    return vec4f(alpha * vec3f(redSample.r, greenSample.g, blueSample.b), alpha);
}

// MARK: Home affordance base

struct HomeAffordanceBaseParameters {
    input: InputRegion,
    addColor: vec4f,
    amount: f32,
    overlayOpacity: f32,
    hasColorMap: u32,
    padding: u32,
}

@group(0) @binding(11) var<storage, read> homeAffordanceBase: HomeAffordanceBaseParameters;

@fragment
fn homeAffordanceBaseFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    if (homeAffordanceBase.hasColorMap == 0u) {
        return vec4f(0.0);
    }
    let surface = sampleInput(homeAffordanceBase.input, position.xy);
    let luminance = dot(surface.rgb, vec3f(0.2126, 0.7152, 0.0722));
    let mapped = textureSampleLevel(secondary, inputSampler, vec2f(luminance, 0.5), 0.0);
    var source = saturate(vec4f(mapped.rrr, 1.0) + homeAffordanceBase.addColor);
    source = homeAffordanceBase.amount * source;
    let destination = (1.0 - source.a) * surface + source;
    let overlay = destination * homeAffordanceBase.overlayOpacity;
    let bothAlpha = destination.a * overlay.a;
    let base = (1.0 - overlay.a) * destination + (1.0 - destination.a) * overlay;
    let multiplied = destination.rgb * 2.0 * overlay.rgb;
    let screened = 2.0 * (overlay.rgb * destination.a + (overlay.a - overlay.rgb) * destination.rgb) - bothAlpha;
    let rgb = base.rgb + mix(multiplied, screened, step(vec3f(destination.a * 0.5), destination.rgb));
    return vec4f(rgb, base.a + bothAlpha);
}
