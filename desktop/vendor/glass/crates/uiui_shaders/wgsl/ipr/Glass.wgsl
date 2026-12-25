//
//  Created by ktiays on 2026/11/9.
//  Copyright (c) 2026 ktiays. All rights reserved.
//

override enableControls: bool = false;
override enableRefraction: bool = false;
override enableEffects: bool = false;

struct GlassBackgroundUniforms {
    displacementMatrix: vec4f,
    innerRefractionAmount: f32,
    innerRefractionInverseHeight: f32,
    outerRefractionAmount: f32,
    outerRefractionInverseHeight: f32,
    refractionThreshold0: f32,
    refractionThreshold1: f32,
    blurRadius: f32,
    edgeBleedBlurRadius: f32,
    edgeBleedAmount: f32,
    edgeBleedInverseHeight: f32,
    shadowAmount: f32,
    shadowInverseHeight: f32,
    shadowOffset: vec2f,
    shadowBlurRadius: f32,
    shadowInverseRadius: f32,
    faceColorMatrix: array<vec2u, 3>,
    bleedColorMatrix: array<vec2u, 3>,
    shadowColorMatrix: array<vec2u, 3>,
    shadowContribution: f32,
    shadowFaceOpacity: f32,
    blurAlpha0: f32,
    blurAlpha1: f32,
    blurAlpha2: f32,
    blurAlpha3: f32,
    blurDistance0: f32,
    blurDistance1: f32,
    blurDistance2: f32,
    blurDistance3: f32,
    edgeBleedDistance0: f32,
    edgeBleedDistance1: f32,
    edgeBleedOpacity: f32,
    faceOpacity: f32,
    bleedDarken: vec2f,
    shadowDistanceOffset: f32,
    shadowOpacity: f32,
    refractionOpacity: f32,
    holdingToneOpacity: f32,
    sdrShadowDistance0: f32,
    sdrShadowInverse: f32,
    ringShadowOffset: vec2f,
    ringShadowStrokeWidth: f32,
    ringShadowRadius: f32,
    ringShadowOpacity: f32,
    ringShadowMask: f32,
    keyFillHighlightDirection: vec2f,
    keyFillHighlightHeight: f32,
    keyFillHighlightSpread: f32,
    keyFillHighlightAmount: f32,
    keyFillHighlightEffectOffset: f32,
    keyFillHighlightColorBias: f32,
    blurFillBlurRadius: f32,
    blurFillLightenOpacity: f32,
    blurFillDarkenOpacity: f32,
    blurFillNormalOpacity: f32,
    aberrationAmount: f32,
    aberrationDirection: vec2f,
}

struct GlassBackgroundExtension {
    inverseAberrationHeight: f32,
    aberrationOffset: f32,
    sdrWhiteValue: f32,
    clampLimit: f32,
    faceColorMatrixMaxLumaComplement: f32,
    preserveHue: u32,
    blurFillEnabled: u32,
    strokeMode: u32,
    highlightExtension: u32,
    wantsHighlightBiasCorrection: u32,
}

struct GlassDrawUniforms {
    field: SDFFieldInput,
    sourceMap: vec4f,
    sourceTextureMap: vec4f,
    sourceClamp: vec4f,
    shapeMap: vec4f,
    shapeClamp: vec4f,
    quad: vec4f,
    partHalfExtent: vec2f,
    partInner: vec2f,
    outerRect: vec4f,
    perCorner: i32,
    nineParts: i32,
    drawsCenter: i32,
    outerParts: i32,
    edrScale: f32,
}

struct GlassForegroundUniforms {
    displacementMatrix: vec4f,
    refractionAmount: f32,
    inverseRefractionHeight: f32,
    refractionOffset: f32,
    aberrationAmount: f32,
    inverseAberrationHeight: f32,
    aberrationOffset: f32,
    aberrationDirection: vec2f,
    edgeStart: f32,
    edgeEnd: f32,
    edgeOpacityStart: f32,
    edgeOpacityEnd: f32,
    refractionDirection: vec2f,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var shape: texture_2d<f32>;
@group(0) @binding(2) var sourceSampler: sampler;
@group(0) @binding(3) var shapeSampler: sampler;
@group(0) @binding(4) var<storage, read> background: GlassBackgroundUniforms;
@group(0) @binding(5) var<storage, read> glassExtension: GlassBackgroundExtension;
@group(0) @binding(6) var<storage, read> glassDraw: GlassDrawUniforms;
@group(0) @binding(7) var<storage, read> glassForeground: GlassForegroundUniforms;

@vertex
fn glassVertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32(index & 1u), f32((index >> 1u) & 1u));
    return vec4f(corner * 2.0 - 1.0, 0.0, 1.0);
}

// MARK: - Shape mapping

fn glassElement(p: vec2f, useBox: bool, perCorner: bool) -> vec4f {
    let field = glassDraw.field;
    return sdfElementTexel(
        p,
        field.halfSize,
        field.radii,
        field.blend,
        perCorner && !useBox,
        field.ovalization,
        field.gradientMatrix,
        useBox
    );
}

struct GlassPartRegion {
    visible: bool,
    insideElement: bool,
    useBox: bool,
    perCorner: bool,
}

fn glassPartRegion(p: vec2f) -> GlassPartRegion {
    let a = abs(p);
    let perCorner = glassDraw.perCorner != 0;
    if (any(a > glassDraw.partHalfExtent)) {
        let inOuter = glassDraw.outerParts != 0 && all(p >= glassDraw.outerRect.xy) && all(p <= glassDraw.outerRect.zw);
        return GlassPartRegion(inOuter, false, false, perCorner);
    }
    if (glassDraw.nineParts == 0) {
        return GlassPartRegion(true, true, false, perCorner);
    }
    let cornerX = a.x >= glassDraw.partInner.x;
    let cornerY = a.y >= glassDraw.partInner.y;
    if (cornerX && cornerY) {
        return GlassPartRegion(true, true, false, perCorner);
    }
    if (!cornerX && !cornerY && glassDraw.drawsCenter == 0) {
        return GlassPartRegion(false, true, true, perCorner);
    }
    return GlassPartRegion(true, true, true, perCorner);
}

fn glassSourcePoint(position: vec2f) -> vec2f {
    return position * glassDraw.sourceMap.xy + glassDraw.sourceMap.zw;
}

fn glassInsideQuad(position: vec2f) -> bool {
    return all(position >= glassDraw.quad.xy) && all(position < glassDraw.quad.zw);
}

fn glassSDFPoint(position: vec2f) -> vec2f {
    let field = glassDraw.field;
    return vec2f(dot(field.elementMatrix.xz, position), dot(field.elementMatrix.yw, position)) + field.elementOffset;
}

// MARK: - Glass background optical pipeline

const kGlassEpsilon: f32 = 1e-6;
const kGlassWidthFloor: f32 = 1e-4;
const kGlassInverseSqrt2: f32 = 0.70710678;
const kRec709Luma: vec3f = vec3f(0.2126, 0.7152, 0.0722);
const kLumaCompressionSaturationBoost: f32 = 0.3;
const kRimHighlightRadialMix: f32 = 0.75;
const kMinClampedChannel: f32 = -0.75;

struct GlassSurfaceSample {
    sourceUV: vec2f,
    shadowField: vec2f,
    ringField: vec2f,
    distance: f32,
    derivativeWidth: f32,
    gradient: vec2f,
    coverage: f32,
    shapeWeight: f32,
    displacementAxis: vec2f,
    quarterTexel: vec2f,
    sourceClamp: vec4f,
    edrScale: f32,
}

fn unpackColorRow(packedRow: vec2u) -> vec4f {
    return vec4f(unpack2x16float(packedRow.x), unpack2x16float(packedRow.y));
}

// Degree-9 odd minimax polynomial approximation to 0.5 * (1 - erf(z) / erf(2)) over z in [-2, 2].
fn glassGaussianShadowFalloff(z: f32) -> f32 {
    let clamped = clamp(z, -2.0, 2.0);
    let z2 = clamped * clamped;
    let poly = (((-0.0005269 * z2 + 0.0076296) * z2 - 0.0482727) * z2 + 0.1836938) * z2 - 0.565899;
    return saturate(0.5 + clamped * poly);
}

fn circularLensProfile(depth: f32, amount: f32, inverseHeight: f32) -> f32 {
    let s = saturate(inverseHeight * depth);
    return amount * (1.0 - saturate(sqrt((2.0 - s) * s)));
}

fn blurRadiusToMipLevel(radius: f32) -> f32 {
    let scaled = select(radius, radius * 0.5 + 1.0, radius < 2.0);
    return max(0.0, log2(scaled));
}

fn sampleBackdropLevel(uv: vec2f, lod: f32, clampRect: vec4f) -> vec4f {
    return textureSampleLevel(source, sourceSampler, clamp(uv, clampRect.xy, clampRect.zw), lod);
}

fn flushSmallChannels(rgb: vec3f) -> vec3f {
    return select(rgb, vec3f(0.0), abs(rgb) < vec3f(kGlassEpsilon));
}

fn unpremultiplyFlushed(color: vec4f) -> vec3f {
    return flushSmallChannels(color.rgb / max(color.a, kGlassEpsilon));
}

fn applyAffineMatrix3x3(c: vec3f, row0: vec4f, row1: vec4f, row2: vec4f) -> vec3f {
    return vec3f(dot(c, row0.xyz), dot(c, row1.xyz), dot(c, row2.xyz)) + vec3f(row0.w, row1.w, row2.w);
}

fn applyLuminanceCompression(c: vec3f, complement: f32) -> vec3f {
    let luma = dot(kRec709Luma, c);
    let scale = saturate(1.0 - luma * complement);
    return mix(vec3f(scale * luma), vec3f(scale) * c, vec3f(1.0 + kLumaCompressionSaturationBoost * (1.0 - scale)));
}

fn applyFaceColorTransfer(rgb: vec3f) -> vec3f {
    var adjusted = rgb;
    if (glassExtension.faceColorMatrixMaxLumaComplement > 0.0) {
        adjusted = applyLuminanceCompression(adjusted, glassExtension.faceColorMatrixMaxLumaComplement);
    }
    return applyAffineMatrix3x3(
        adjusted,
        unpackColorRow(background.faceColorMatrix[0]),
        unpackColorRow(background.faceColorMatrix[1]),
        unpackColorRow(background.faceColorMatrix[2])
    );
}

fn sampleMipBox4(center: vec2f, lod: f32, quarterTexel: vec2f, clampRect: vec4f) -> vec4f {
    let delta = lod * quarterTexel;
    let sum = sampleBackdropLevel(center + vec2f(delta.x, delta.y), lod, clampRect) +
        sampleBackdropLevel(center + vec2f(delta.x, -delta.y), lod, clampRect) +
        sampleBackdropLevel(center + vec2f(-delta.x, delta.y), lod, clampRect) +
        sampleBackdropLevel(center + vec2f(-delta.x, -delta.y), lod, clampRect);
    return sum * 0.25;
}

// Symmetric 7-tap triangular spectral dispersion around `center` along `offset`.
fn sampleSpectralDispersion(center: vec2f, offset: vec2f, radius: f32, quarterTexel: vec2f, clampRect: vec4f) -> vec4f {
    let lod = blurRadiusToMipLevel(radius);
    if (offset.x == 0.0 && offset.y == 0.0) {
        let box = sampleMipBox4(center, lod, quarterTexel, clampRect);
        return vec4f(flushSmallChannels(box.rgb), box.a);
    }
    var accumRGB = vec3f(0.0);
    var accumAlpha = 0.0;
    for (var tap: i32 = -3; tap <= 3; tap += 1) {
        let s = f32(tap) * (1.0 / 3.0);
        let box = sampleMipBox4(center + s * offset, lod, quarterTexel, clampRect);
        let straight = flushSmallChannels(box.rgb) / max(box.a, kGlassEpsilon);
        let weightR = max(0.0, s);
        let weightG = 1.0 - abs(s);
        let weightB = max(0.0, -s);
        accumRGB += vec3f(weightR * straight.r, weightG * straight.g, weightB * straight.b);
        accumAlpha += box.a;
    }
    let meanAlpha = accumAlpha * (1.0 / 7.0);
    let rgb = accumRGB * vec3f(0.5, 1.0 / 3.0, 0.5);
    return vec4f(rgb * meanAlpha, meanAlpha);
}

fn evaluateLayeredBlurRadius(shiftedDistance: f32) -> f32 {
    let knotsLo = vec3f(background.blurDistance0, background.blurDistance1, background.blurDistance2);
    let knotsHi = vec3f(background.blurDistance1, background.blurDistance2, background.blurDistance3);
    let invSpan = 1.0 / (knotsHi - knotsLo);
    let ramp = saturate((vec3f(shiftedDistance) - knotsLo) * invSpan);
    let deltaWidths = vec3f(background.blurAlpha1, background.blurAlpha2, background.blurAlpha3);
    let weighted = deltaWidths * ramp;
    let effectiveWidth = background.blurAlpha0 - (weighted.x + weighted.y + weighted.z);
    return background.blurRadius * effectiveWidth;
}

fn evaluateRimHighlight(surface: GlassSurfaceSample) -> f32 {
    if (background.keyFillHighlightHeight <= 0.0 || surface.shapeWeight == 0.0) {
        return 0.0;
    }
    let height = background.keyFillHighlightHeight;
    let shifted = background.keyFillHighlightEffectOffset + surface.distance;
    let depth = -shifted;
    let halfWidth = surface.derivativeWidth * 0.5;
    let interiorMode = glassExtension.strokeMode == 0u;
    if (shifted >= halfWidth || select(surface.coverage >= 1.0, depth >= height + halfWidth, interiorMode)) {
        return 0.0;
    }
    let invWidth = 1.0 / surface.derivativeWidth;
    var radial = 1.0;
    if (interiorMode) {
        let t = 1.0 - saturate(depth / height);
        radial = mix(select(0.0, 1.0, t != 0.0), t, kRimHighlightRadialMix);
    }
    let innerEdge = select(1.0 - surface.coverage, saturate(fma(shifted + height, invWidth, 0.5)), interiorMode);
    let outerEdge = saturate(fma(depth, invWidth, 0.5));
    let envelope = radial * surface.shapeWeight * innerEdge * outerEdge;

    let spread = background.keyFillHighlightSpread;
    let invSpread = 1.0 / max(1.0 - spread, kGlassEpsilon);
    let alignment = dot(background.keyFillHighlightDirection, surface.gradient);
    let lobes = saturate((vec2f(alignment, -alignment) - spread) * invSpread) * envelope;
    let response = lobes / max(background.keyFillHighlightAmount * (1.0 - lobes) + 1.0, vec2f(kGlassEpsilon));
    return response.x + response.y;
}

fn evaluateRingShadow(surface: GlassSurfaceSample) -> f32 {
    if (background.ringShadowOpacity <= 0.0 || (surface.coverage <= 0.0 && background.ringShadowMask >= 1.0)) {
        return 0.0;
    }
    let invRadius = 1.0 / max(background.ringShadowRadius, kGlassEpsilon);
    let r0 = invRadius * surface.ringField.x;
    let r1 = r0 + background.ringShadowStrokeWidth * invRadius;
    let band = saturate(
        glassGaussianShadowFalloff(r0 * kGlassInverseSqrt2) - glassGaussianShadowFalloff(r1 * kGlassInverseSqrt2)
    );
    return background.ringShadowOpacity * surface.ringField.y * band * mix(1.0, surface.coverage, background.ringShadowMask);
}

fn evaluateDropShadow(surface: GlassSurfaceSample, shadowCoverageOut: ptr<function, f32>) -> vec4f {
    *shadowCoverageOut = 0.0;
    if (surface.coverage >= 1.0) {
        return vec4f(0.0);
    }
    let falloff = glassGaussianShadowFalloff(background.shadowInverseRadius * surface.shadowField.x);
    let shadowCoverage = falloff * surface.shadowField.y * background.shadowOpacity;
    *shadowCoverageOut = shadowCoverage;
    let row0 = unpackColorRow(background.shadowColorMatrix[0]);
    let row1 = unpackColorRow(background.shadowColorMatrix[1]);
    let row2 = unpackColorRow(background.shadowColorMatrix[2]);
    var shadowTint: vec4f;
    if (enableEffects && background.shadowContribution > kGlassEpsilon) {
        let shift = circularLensProfile(
            -(background.shadowDistanceOffset + surface.distance),
            background.shadowAmount,
            background.shadowInverseHeight
        );
        let readUV = surface.sourceUV + shift * surface.displacementAxis;
        let backdropSample = sampleBackdropLevel(readUV, blurRadiusToMipLevel(background.shadowBlurRadius), surface.sourceClamp);
        let straight = unpremultiplyFlushed(backdropSample);
        let weight = background.shadowContribution;
        let matrixRGB = vec3f(dot(straight, row0.xyz), dot(straight, row1.xyz), dot(straight, row2.xyz)) * weight +
            vec3f(row0.w, row1.w, row2.w);
        shadowTint = vec4f(matrixRGB, mix(background.shadowFaceOpacity, 1.0, weight));
    } else {
        shadowTint = vec4f(row0.w, row1.w, row2.w, background.shadowFaceOpacity);
    }
    return shadowTint * shadowCoverage;
}

fn evaluateFaceLayer(surface: GlassSurfaceSample) -> vec4f {
    if (surface.coverage <= 0.0) {
        return vec4f(0.0);
    }
    let depth = -surface.distance;
    var primarySample: vec4f;

    if (enableRefraction) {
        let innerShift = circularLensProfile(depth, background.innerRefractionAmount, background.innerRefractionInverseHeight);
        let radius = evaluateLayeredBlurRadius(innerShift + surface.distance);
        let refractedUV = surface.sourceUV + innerShift * surface.displacementAxis;
        if (enableEffects && background.aberrationAmount != 0.0) {
            let m = background.displacementMatrix;
            let dir = background.aberrationDirection;
            let rowX = vec2f(dot(m.xy, dir), dir.x * m.y - dir.y * m.x);
            let rowY = vec2f(dot(m.zw, dir), dir.x * m.w - dir.y * m.z);
            let axis = vec2f(dot(rowY, surface.gradient), dot(rowX, surface.gradient));
            let amplitude = circularLensProfile(
                depth - glassExtension.aberrationOffset,
                background.aberrationAmount,
                glassExtension.inverseAberrationHeight
            );
            primarySample = sampleSpectralDispersion(
                refractedUV, amplitude * axis, radius, surface.quarterTexel, surface.sourceClamp
            );
        } else {
            primarySample = sampleBackdropLevel(refractedUV, blurRadiusToMipLevel(radius), surface.sourceClamp);
            primarySample = vec4f(flushSmallChannels(primarySample.rgb), primarySample.a);
        }
    } else {
        let uniformRadius = background.blurAlpha0 * background.blurRadius;
        primarySample = sampleBackdropLevel(surface.sourceUV, blurRadiusToMipLevel(uniformRadius), surface.sourceClamp);
        primarySample = vec4f(flushSmallChannels(primarySample.rgb), primarySample.a);
    }

    var face = vec4f(primarySample.rgb / max(primarySample.a, kGlassEpsilon), 1.0);

    if (enableControls && glassExtension.blurFillEnabled != 0u) {
        let fillLod = blurRadiusToMipLevel(background.blurFillBlurRadius);
        let delta = fillLod * (0.25 / vec2f(textureDimensions(source)));
        let fillAvg = 0.5 * (
            sampleBackdropLevel(surface.sourceUV + delta, fillLod, surface.sourceClamp) +
            sampleBackdropLevel(surface.sourceUV - delta, fillLod, surface.sourceClamp)
        );
        let fillRGB = unpremultiplyFlushed(fillAvg);
        let darken = background.blurFillDarkenOpacity;
        let lighten = background.blurFillLightenOpacity;
        let blended = lighten * max(face.rgb, fillRGB) +
            darken * min(face.rgb, fillRGB) +
            (1.0 - darken - lighten) * face.rgb;
        face = vec4f(mix(blended, fillRGB, vec3f(background.blurFillNormalOpacity)), 1.0);
    }

    if (enableRefraction && background.refractionOpacity > 0.0) {
        let span = background.refractionThreshold1 - background.refractionThreshold0;
        let mixFactor = saturate((surface.distance - background.refractionThreshold0) / span);
        if (mixFactor > 0.0) {
            let outerShift = circularLensProfile(depth, background.outerRefractionAmount, background.outerRefractionInverseHeight);
            let outerRadius = evaluateLayeredBlurRadius(outerShift + surface.distance);
            let outerUV = surface.sourceUV + outerShift * surface.displacementAxis;
            var outerSample = sampleBackdropLevel(outerUV, blurRadiusToMipLevel(outerRadius), surface.sourceClamp);
            outerSample = vec4f(flushSmallChannels(outerSample.rgb), outerSample.a);
            face = mix(face, outerSample, vec4f(background.refractionOpacity * mixFactor));
        }
    }

    if (background.faceOpacity > 0.0) {
        let transferred = applyFaceColorTransfer(face.rgb);
        face = vec4f(mix(face.rgb, transferred, vec3f(background.faceOpacity)), face.a);
    }

    if (enableEffects && background.edgeBleedOpacity > 0.0) {
        let lo = background.edgeBleedDistance0;
        let span = background.edgeBleedDistance1 - lo;
        let band = saturate((surface.distance - lo) / span);
        if (band > 0.0) {
            let bleedShift = circularLensProfile(depth, background.edgeBleedAmount, background.edgeBleedInverseHeight);
            let bleedUV = surface.sourceUV + bleedShift * surface.displacementAxis;
            let bleedSample = sampleBackdropLevel(bleedUV, blurRadiusToMipLevel(background.edgeBleedBlurRadius), surface.sourceClamp);
            let bleedRGB = applyAffineMatrix3x3(
                unpremultiplyFlushed(bleedSample),
                unpackColorRow(background.bleedColorMatrix[0]),
                unpackColorRow(background.bleedColorMatrix[1]),
                unpackColorRow(background.bleedColorMatrix[2])
            );
            let luma = saturate(dot(face.rgb, kRec709Luma));
            let darkenParams = background.bleedDarken;
            let tone = darkenParams.x * luma + darkenParams.y;
            let shaped = tone * tone * band;
            let weight = shaped * shaped * background.edgeBleedOpacity;
            face = vec4f(mix(face.rgb, bleedRGB, vec3f(weight)), face.a);
        }
    }

    return face;
}

fn applyRimLighting(composited: vec4f, highlight: f32, surface: GlassSurfaceSample) -> vec4f {
    var rgb = composited.rgb;
    var backdrop = vec3f(0.0);
    if (composited.a < 1.0) {
        let original = sampleBackdropLevel(surface.sourceUV, 0.0, surface.sourceClamp);
        backdrop = unpremultiplyFlushed(original);
        var exterior = backdrop;
        if (background.faceOpacity > 0.0) {
            var transferred = applyFaceColorTransfer(backdrop);
            if (glassExtension.wantsHighlightBiasCorrection != 0u) {
                transferred = select(
                    max(transferred, backdrop),
                    min(transferred, backdrop),
                    background.keyFillHighlightColorBias < 0.0
                );
            }
            exterior = mix(backdrop, transferred, vec3f(background.faceOpacity * highlight));
        }
        rgb = exterior * (1.0 - composited.a) + composited.rgb;
    }
    let bias = background.keyFillHighlightColorBias * highlight;
    let curved = (vec3f(1.0) + vec3f(bias) * (vec3f(3.0) - vec3f(2.0) * rgb)) * rgb;
    let extension = select(0.0, 1.0, glassExtension.highlightExtension != 0u) * highlight;
    let litAlpha = composited.a + (1.0 - composited.a) * extension;
    return vec4f(curved - (1.0 - litAlpha) * backdrop, litAlpha);
}

fn applyToneHoldAndClamp(colorIn: vec4f, distance: f32, edrScale: f32) -> vec4f {
    var color = colorIn;
    if (background.holdingToneOpacity > 0.0) {
        let holdRamp = 1.0 - saturate((distance - background.sdrShadowDistance0) * background.sdrShadowInverse);
        let clampedAlpha = saturate(color.a);
        let held = vec4f(glassExtension.sdrWhiteValue * color.rgb * clampedAlpha / max(color.a, kGlassEpsilon), clampedAlpha);
        color = mix(color, held, vec4f(holdRamp * background.holdingToneOpacity));
    }
    if (glassExtension.clampLimit > 0.0) {
        let limit = glassExtension.clampLimit;
        var straight = color.rgb / max(color.a, kGlassEpsilon);
        if (glassExtension.preserveHue != 0u) {
            let peak = max(max(straight.x, straight.y), straight.z);
            if (peak > limit) {
                straight *= limit / peak;
            }
        } else {
            straight = clamp(straight, vec3f(kMinClampedChannel), vec3f(limit));
        }
        color = vec4f(straight * color.a, color.a);
    }
    return vec4f(edrScale * color.rgb, color.a);
}

fn shadeGlassBackground(surface: GlassSurfaceSample) -> vec4f {
    let highlight = select(0.0, evaluateRimHighlight(surface), enableControls);
    let ring = select(0.0, evaluateRingShadow(surface), enableControls);

    var shadowCoverage = 0.0;
    let shadow = evaluateDropShadow(surface, &shadowCoverage);
    if (surface.coverage == 0.0 && shadowCoverage < kGlassEpsilon && (!enableControls || (highlight < kGlassEpsilon && ring < kGlassEpsilon))) {
        return vec4f(0.0);
    }

    let face = evaluateFaceLayer(surface);
    var composited = mix(shadow, face, vec4f(surface.coverage));
    if (enableControls) {
        composited = composited * (1.0 - ring) + vec4f(0.0, 0.0, 0.0, ring);
        if (highlight > kGlassEpsilon) {
            composited = applyRimLighting(composited, highlight, surface);
        }
    }
    return applyToneHoldAndClamp(composited, surface.distance, surface.edrScale);
}

fn buildSurfaceSample(
    sourceUV: vec2f,
    shadowField: vec2f,
    ringField: vec2f,
    distance: f32,
    derivativeWidth: f32,
    gradient: vec2f,
    coverage: f32,
    shapeWeight: f32
) -> GlassSurfaceSample {
    let m = background.displacementMatrix;
    let displacementAxis = vec2f(dot(gradient, m.xy), dot(gradient, m.zw));
    return GlassSurfaceSample(
        sourceUV,
        shadowField,
        ringField,
        distance,
        derivativeWidth,
        gradient,
        coverage,
        shapeWeight,
        displacementAxis,
        vec2f(0.0),
        glassDraw.sourceClamp,
        glassDraw.edrScale
    );
}

struct GlassFastResult {
    hit: bool,
    color: vec4f,
}

fn shadeGlassInteriorFast(p: vec2f) -> vec4f {
    let sourceUV = p * glassDraw.sourceMap.xy + glassDraw.sourceMap.zw;
    let uniformRadius = background.blurAlpha0 * background.blurRadius;
    var primarySample = sampleBackdropLevel(sourceUV, blurRadiusToMipLevel(uniformRadius), glassDraw.sourceClamp);
    primarySample = vec4f(flushSmallChannels(primarySample.rgb), primarySample.a);
    var face = vec4f(primarySample.rgb / max(primarySample.a, kGlassEpsilon), 1.0);
    if (enableControls && glassExtension.blurFillEnabled != 0u) {
        let fillLod = blurRadiusToMipLevel(background.blurFillBlurRadius);
        let delta = fillLod * (0.25 / vec2f(textureDimensions(source)));
        let fillAvg = 0.5 * (
            sampleBackdropLevel(sourceUV + delta, fillLod, glassDraw.sourceClamp) +
            sampleBackdropLevel(sourceUV - delta, fillLod, glassDraw.sourceClamp)
        );
        let fillRGB = unpremultiplyFlushed(fillAvg);
        let darken = background.blurFillDarkenOpacity;
        let lighten = background.blurFillLightenOpacity;
        let blended = lighten * max(face.rgb, fillRGB) +
            darken * min(face.rgb, fillRGB) +
            (1.0 - darken - lighten) * face.rgb;
        face = vec4f(mix(blended, fillRGB, vec3f(background.blurFillNormalOpacity)), 1.0);
    }
    if (background.faceOpacity > 0.0) {
        let transferred = applyFaceColorTransfer(face.rgb);
        face = vec4f(mix(face.rgb, transferred, vec3f(background.faceOpacity)), face.a);
    }
    return vec4f(glassDraw.edrScale * face.rgb, face.a);
}

fn glassInteriorDistanceSafe(dHi: f32, margin: f32) -> bool {
    if (dHi >= -1.0) {
        return false;
    }
    if (enableRefraction) {
        if (background.innerRefractionAmount != 0.0 && (-dHi) * background.innerRefractionInverseHeight < 1.0) {
            return false;
        }
        let ascendingKnots = background.blurDistance1 > background.blurDistance0 &&
            background.blurDistance2 > background.blurDistance1 &&
            background.blurDistance3 > background.blurDistance2;
        if (background.blurRadius != 0.0 &&
            (background.blurAlpha1 != 0.0 || background.blurAlpha2 != 0.0 || background.blurAlpha3 != 0.0) &&
            (!ascendingKnots || dHi > background.blurDistance0)) {
            return false;
        }
        if (background.refractionOpacity > 0.0) {
            return false;
        }
    }
    if (enableEffects && background.edgeBleedOpacity > 0.0) {
        if (!(background.edgeBleedDistance1 > background.edgeBleedDistance0 && dHi <= background.edgeBleedDistance0)) {
            return false;
        }
    }
    if (enableControls) {
        if (background.ringShadowOpacity > 0.0) {
            return false;
        }
        if (background.keyFillHighlightHeight > 0.0 &&
            glassExtension.strokeMode == 0u &&
            (-dHi) < background.keyFillHighlightHeight + margin) {
            return false;
        }
    }
    return true;
}

fn glassBackgroundFieldTryFast(p: vec2f) -> GlassFastResult {
    let shapeUV = p * glassDraw.shapeMap.xy + glassDraw.shapeMap.zw;
    let shapeClamp = glassDraw.shapeClamp;
    let field = textureSampleLevel(shape, shapeSampler, clamp(shapeUV, shapeClamp.xy, shapeClamp.zw), 0.0);
    let fw = fwidth(field.x);
    if (any(p < glassDraw.quad.xy - 1.0) || any(p >= glassDraw.quad.zw + 1.0)) {
        return GlassFastResult(true, vec4f(0.0));
    }
    if (all(p >= glassDraw.quad.xy + 1.5) && all(p < glassDraw.quad.zw - 1.5) && field.w >= 0.999) {
        let margin = 3.0 * max(fw, 0.5);
        if (glassInteriorDistanceSafe(field.x + margin, margin)) {
            return GlassFastResult(true, shadeGlassInteriorFast(p));
        }
    }
    return GlassFastResult(false, vec4f(0.0));
}

fn glassBackgroundSDFTryFast(p: vec2f) -> GlassFastResult {
    let sdfPoint = glassSDFPoint(p);
    let fm = glassDraw.field.elementMatrix;
    let margin = 2.0 * (0.5 * (abs(fm.x) + abs(fm.z) + abs(fm.y) + abs(fm.w)));
    let a = abs(sdfPoint);
    if (any(a > glassDraw.partHalfExtent + margin)) {
        if (glassDraw.outerParts == 0 ||
            any(sdfPoint < glassDraw.outerRect.xy - margin) ||
            any(sdfPoint > glassDraw.outerRect.zw + margin)) {
            return GlassFastResult(true, vec4f(0.0));
        }
        return GlassFastResult(false, vec4f(0.0));
    }
    if (all(a + margin < glassDraw.partHalfExtent)) {
        let useBox = glassDraw.nineParts != 0 && all(a + margin < glassDraw.partInner);
        let element = glassElement(sdfPoint, useBox, glassDraw.perCorner != 0);
        if (glassInteriorDistanceSafe(element.x + margin, margin)) {
            return GlassFastResult(true, shadeGlassInteriorFast(p));
        }
    }
    return GlassFastResult(false, vec4f(0.0));
}

@fragment
fn glassBackgroundFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let p = position.xy;
    let visible = glassInsideQuad(p);
    let shapeUV = p * glassDraw.shapeMap.xy + glassDraw.shapeMap.zw;
    let shapeClamp = glassDraw.shapeClamp;
    let field = textureSample(shape, shapeSampler, clamp(shapeUV, shapeClamp.xy, shapeClamp.zw));
    let d = field.x;
    let fw = max(fwidth(d), kGlassWidthFloor);
    if (!visible) {
        return vec4f(0.0);
    }
    let cov = field.w * saturate(-d / fw + 0.5);
    var shadowField = vec2f(0.0);
    if (cov < 1.0 && background.shadowOpacity > 0.0) {
        shadowField = textureSample(shape, shapeSampler, clamp(background.shadowOffset + shapeUV, shapeClamp.xy, shapeClamp.zw)).xw;
    }
    var ringField = vec2f(0.0);
    if (enableControls && background.ringShadowOpacity > 0.0 && (cov > 0.0 || background.ringShadowMask < 1.0)) {
        ringField = textureSample(shape, shapeSampler, clamp(background.ringShadowOffset + shapeUV, shapeClamp.xy, shapeClamp.zw)).xw;
    }
    let surface = buildSurfaceSample(glassSourcePoint(p), shadowField, ringField, d, fw, field.yz, cov, field.w);
    return shadeGlassBackground(surface);
}

@fragment
fn glassBackgroundSDFFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let p = position.xy;
    let sdfPoint = glassSDFPoint(p);
    let sourceUV = glassSourcePoint(p);
    let part = glassPartRegion(sdfPoint);
    let element = glassElement(sdfPoint, part.useBox, part.perCorner);
    let rawWidth = max(fwidth(element.x), kGlassWidthFloor);
    if (!part.visible) {
        return vec4f(0.0);
    }
    let insideElement = part.insideElement;
    let d = select(0.0, element.x, insideElement);
    let grad = select(vec2f(0.0), element.yz, insideElement);
    let fw = select(kGlassWidthFloor, rawWidth, insideElement);
    let cov = select(0.0, element.w * saturate(-d / fw + 0.5), insideElement);

    var shadowField = vec2f(0.0);
    if (cov < 1.0 && background.shadowOpacity > 0.0) {
        shadowField = glassElement(sdfPoint + background.shadowOffset, false, part.perCorner).xw;
    }
    var ringField = vec2f(0.0);
    if (enableControls && background.ringShadowOpacity > 0.0 && (cov > 0.0 || background.ringShadowMask < 1.0)) {
        ringField = glassElement(background.ringShadowOffset + sdfPoint, false, part.perCorner).xw;
    }
    let surface = buildSurfaceSample(sourceUV, shadowField, ringField, d, fw, grad, cov, select(0.0, 1.0, insideElement));
    return shadeGlassBackground(surface);
}

// MARK: - Glass foreground

fn rotatedMatrixRow(matrixRow: vec2f, direction: vec2f) -> vec2f {
    return vec2f(dot(matrixRow, direction), direction.x * matrixRow.y - direction.y * matrixRow.x);
}

fn evaluateForegroundLensProfile(depth: f32, offset: f32, invHeight: f32, amount: f32) -> f32 {
    let s = saturate((depth - offset) * invHeight);
    return amount * (1.0 - saturate(sqrt((2.0 - s) * s)));
}

fn sampleForegroundSource(position: vec2f) -> vec4f {
    let uv = position * glassDraw.sourceTextureMap.xy + glassDraw.sourceTextureMap.zw;
    return textureSample(source, sourceSampler, clamp(uv, glassDraw.sourceClamp.xy, glassDraw.sourceClamp.zw));
}

// Symmetric 7-tap spectral dispersion around `center` along `offset`.
fn sampleForegroundDispersion(center: vec2f, offset: vec2f) -> vec4f {
    if (offset.x == 0.0 && offset.y == 0.0) {
        let uv = center * glassDraw.sourceTextureMap.xy + glassDraw.sourceTextureMap.zw;
        let sampleColor = textureSampleLevel(
            source, sourceSampler, clamp(uv, glassDraw.sourceClamp.xy, glassDraw.sourceClamp.zw), 0.0
        );
        let straight = sampleColor.rgb / max(sampleColor.a, 1e-6);
        return vec4f(straight, sampleColor.a);
    }
    var accumRGB = vec3f(0.0);
    var accumAlpha = 0.0;
    for (var tap: i32 = -3; tap <= 3; tap += 1) {
        let s = f32(tap) * (1.0 / 3.0);
        let sampleColor = sampleForegroundSource(center + s * offset);
        let straight = sampleColor.rgb / max(sampleColor.a, 1e-6);
        let weightR = max(0.0, s);
        let weightG = 1.0 - abs(s);
        let weightB = max(0.0, -s);
        accumRGB += vec3f(weightR * straight.r, weightG * straight.g, weightB * straight.b);
        accumAlpha += sampleColor.a;
    }
    let rgb = accumRGB * vec3f(0.5, 1.0 / 3.0, 0.5);
    let meanAlpha = accumAlpha * (1.0 / 7.0);
    return vec4f(rgb, meanAlpha);
}

fn shadeGlassForeground(sourcePoint: vec2f, shapeField: vec4f, visible: bool, edrScale: f32) -> vec4f {
    let d = shapeField.x;
    let derivativeWidth = fwidth(d);
    if (!visible || shapeField.w < 0.001) {
        return vec4f(0.0);
    }
    let coverage = saturate(0.5 - d / max(derivativeWidth, 1e-4)) * shapeField.w;
    let depth = -d;
    let grad = shapeField.yz;
    let m = glassForeground.displacementMatrix;

    let refractionAxis = vec2f(
        dot(rotatedMatrixRow(m.xy, glassForeground.refractionDirection), grad),
        dot(rotatedMatrixRow(m.zw, glassForeground.refractionDirection), grad)
    );
    let refractionMagnitude = evaluateForegroundLensProfile(
        depth,
        glassForeground.refractionOffset,
        glassForeground.inverseRefractionHeight,
        glassForeground.refractionAmount
    );
    let refractedCenter = sourcePoint + refractionMagnitude * refractionAxis;

    let dispersionAxis = vec2f(
        dot(rotatedMatrixRow(m.zw, glassForeground.aberrationDirection), grad),
        dot(rotatedMatrixRow(m.xy, glassForeground.aberrationDirection), grad)
    );
    let dispersionMagnitude = evaluateForegroundLensProfile(
        depth,
        glassForeground.aberrationOffset,
        glassForeground.inverseAberrationHeight,
        glassForeground.aberrationAmount
    );
    let dispersionOffset = dispersionMagnitude * dispersionAxis;

    let dispersed = sampleForegroundDispersion(refractedCenter, dispersionOffset);
    let alpha = coverage * dispersed.a;
    let premultiplied = vec4f(dispersed.rgb * (alpha * edrScale), alpha);
    let edgeSpan = glassForeground.edgeEnd - glassForeground.edgeStart;
    let edgeRamp = saturate((d - glassForeground.edgeStart) / edgeSpan);
    let edgeMaskOpacity = mix(glassForeground.edgeOpacityStart, glassForeground.edgeOpacityEnd, edgeRamp);
    return (1.0 - edgeMaskOpacity) * premultiplied;
}

@fragment
fn glassForegroundFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let p = position.xy;
    let shapeUV = p * glassDraw.shapeMap.xy + glassDraw.shapeMap.zw;
    let field = textureSample(shape, shapeSampler, clamp(shapeUV, glassDraw.shapeClamp.xy, glassDraw.shapeClamp.zw));
    return shadeGlassForeground(glassSourcePoint(p), field, glassInsideQuad(p), glassDraw.edrScale);
}

@fragment
fn glassForegroundSDFFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let p = position.xy;
    let sdfPoint = glassSDFPoint(p);
    let part = glassPartRegion(sdfPoint);
    let field = glassElement(sdfPoint, part.useBox, part.perCorner);
    return shadeGlassForeground(glassSourcePoint(p), field, part.visible, glassDraw.edrScale);
}
