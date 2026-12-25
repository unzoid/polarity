// Every program works in window pixels, whatever part of them its target holds.

/// The part of the window's pixels the bound target holds.
struct Target {
    origin: vec2f,
    size: vec2f,
}

@group(0) @binding(20) var<storage, read> bound: Target;

fn window_pixel(position: vec4f) -> vec2f {
    return position.xy + bound.origin;
}

fn target_position(pixel: vec2f) -> vec4f {
    let unit = (pixel - bound.origin) / bound.size;
    return vec4f(unit.x * 2.0 - 1.0, 1.0 - unit.y * 2.0, 0.0, 1.0);
}
