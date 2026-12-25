@fragment
fn displacementMapFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let p = window_pixel(position);
    return 0.25 * (displacedAt(p + kFine0, p) + displacedAt(p + kFine1, p) + displacedAt(p + kFine2, p) +
        displacedAt(p + kFine3, p));
}
