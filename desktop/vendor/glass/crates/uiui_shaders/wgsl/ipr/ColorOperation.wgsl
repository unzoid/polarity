//
//  Created by ktiays on 2026/11/9.
//  Copyright (c) 2026 ktiays. All rights reserved.
//

const kColorOperationModulate: u32 = 0u;
const kColorOperationMatrix3x3: u32 = 1u;
const kColorOperationMatrix3x3Bias: u32 = 2u;
const kColorOperationMatrix3x3BiasAlphaScale: u32 = 3u;
const kColorOperationMatrix4x4Bias: u32 = 4u;
const kColorOperationMatrix4x4BiasPremultiplied: u32 = 5u;
const kColorOperationMinimumAlpha: f32 = 1e-4;

fn multiplyColorMatrix3x3(inputRGB: vec3f, c0: vec4f, c1: vec4f, c2: vec4f) -> vec3f {
    return c0.rgb * inputRGB.r + c1.rgb * inputRGB.g + c2.rgb * inputRGB.b;
}

fn multiplyColorMatrix4x4(inputColor: vec4f, c0: vec4f, c1: vec4f, c2: vec4f, c3: vec4f, c4: vec4f) -> vec4f {
    return c0 * inputColor.r + c1 * inputColor.g + c2 * inputColor.b + c3 * inputColor.a + c4;
}

fn colorOperation(color: vec4f, columns: array<vec4f, 5>, operation: u32) -> vec4f {
    let c0 = columns[0];
    let c1 = columns[1];
    let c2 = columns[2];
    let c3 = columns[3];
    let c4 = columns[4];
    switch (operation) {
        case kColorOperationMatrix3x3: {
            return vec4f(multiplyColorMatrix3x3(color.rgb, c0, c1, c2), color.a);
        }
        case kColorOperationMatrix3x3Bias, kColorOperationMatrix3x3BiasAlphaScale: {
            let rgb = multiplyColorMatrix3x3(color.rgb, c0, c1, c2) + c4.rgb * color.a;
            return vec4f(rgb, color.a);
        }
        case kColorOperationMatrix4x4Bias: {
            let straight = color.rgb / max(color.a, kColorOperationMinimumAlpha);
            let mapped = multiplyColorMatrix4x4(vec4f(straight, color.a), c0, c1, c2, c3, c4);
            let alpha = saturate(mapped.a);
            return vec4f(mapped.rgb * alpha, alpha);
        }
        case kColorOperationMatrix4x4BiasPremultiplied: {
            let mapped = multiplyColorMatrix4x4(color, c0, c1, c2, c3, c4);
            return vec4f(mapped.rgb, saturate(mapped.a));
        }
        default: {
            return color;
        }
    }
}
