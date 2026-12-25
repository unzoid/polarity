// Draws the shapes of a field in one pass. The arithmetic of a shape and of two that meet is IPR's.

struct Element {
    /// Window pixels to the element's centred points.
    matrix: vec4f,
    offset: vec2f,
    half_size: vec2f,
    radii: vec4f,
    gradient_matrix: vec4f,
    blend: vec2f,
    ovalization: f32,
    grow: f32,
    per_corner: u32,
    /// 0: replaces, 1: unites, 2: is cut out.
    combine: u32,
}

struct Elements {
    first: u32,
    count: u32,
    smoothness: f32,
}

@group(0) @binding(22) var<storage, read> elements: array<Element>;
@group(0) @binding(3) var<storage, read> drawn: Elements;

@fragment
fn field_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = window_pixel(position);
    var field = vec4f(0.0);
    for (var index = 0u; index < drawn.count; index += 1u) {
        let element = elements[drawn.first + index];
        let p = vec2f(dot(element.matrix.xz, pixel), dot(element.matrix.yw, pixel)) + element.offset;
        if (any(abs(p) > element.half_size + element.grow)) {
            continue;
        }
        let shape = sdfElementTexel(
            p, element.half_size, element.radii, element.blend, element.per_corner != 0u, element.ovalization,
            element.gradient_matrix, false
        );
        if (element.combine == 1u) {
            field = sdfUnion(shape, field, drawn.smoothness);
        } else if (element.combine == 2u) {
            field = sdfSubtraction(shape, field, drawn.smoothness);
        } else {
            field = shape;
        }
    }
    return field;
}
