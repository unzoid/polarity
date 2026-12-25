//
//  Created by ktiays on 2026/11/9.
//  Copyright (c) 2026 ktiays. All rights reserved.
//

// The sample clamp every module that samples a source's region shares (ShaderTypes.h's
// `clampUVToSampleRect`), assembled before the module's own file.

// ShaderTypes.h `clampUVToSampleRect`: linear filtering never reads outside the initialized texels.
fn clampUVToSampleRect(uv: vec2f, sampleRect: vec4f, textureSize: vec2f) -> vec2f {
    let halfTexel = 0.5 / textureSize;
    let lo = sampleRect.xy + halfTexel;
    let hi = sampleRect.zw - halfTexel;
    return clamp(uv, min(lo, hi), max(lo, hi));
}
