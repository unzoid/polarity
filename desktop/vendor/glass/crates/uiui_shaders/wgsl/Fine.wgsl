// Glass bends what is behind it more and more towards its edge, and its light is thinner than a pixel.
// One look at the middle of each pixel, as IPR takes it, leaves steps there on displays with large
// pixels. These points on a turned grid see an edge at four places in x and in y.

const kFine0: vec2f = vec2f(-0.125, -0.375);
const kFine1: vec2f = vec2f(0.375, -0.125);
const kFine2: vec2f = vec2f(0.125, 0.375);
const kFine3: vec2f = vec2f(-0.375, 0.125);

/// How wide an edge of `field` is for one of the points. They lie up to 0.75 pixels apart, which makes
/// up the rest of the width.
fn fineWidth(field: f32) -> f32 {
    return fwidth(field) - 0.75 * length(vec2f(dpdx(field), dpdy(field)));
}
