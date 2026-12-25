
@fragment
fn glassBackgroundFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let p = window_pixel(position);
    let visibility = glassVisibility(p);
    let fast = glassBackgroundFieldTryFast(p);
    if (fast.hit) {
        return fast.color * visibility;
    }
    let sum = glassBackgroundAt(p + kFine0, p) + glassBackgroundAt(p + kFine1, p) +
        glassBackgroundAt(p + kFine2, p) + glassBackgroundAt(p + kFine3, p);
    return 0.25 * sum * visibility;
}

@fragment
fn glassBackgroundSDFFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let p = window_pixel(position);
    let visibility = glassVisibility(p);
    let fast = glassBackgroundSDFTryFast(p);
    if (fast.hit) {
        return fast.color * visibility;
    }
    let sum = glassBackgroundSDFAt(p + kFine0, p) + glassBackgroundSDFAt(p + kFine1, p) +
        glassBackgroundSDFAt(p + kFine2, p) + glassBackgroundSDFAt(p + kFine3, p);
    return 0.25 * sum * visibility;
}

@fragment
fn glassForegroundFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let p = window_pixel(position);
    let sum = glassForegroundAt(p + kFine0, p) + glassForegroundAt(p + kFine1, p) +
        glassForegroundAt(p + kFine2, p) + glassForegroundAt(p + kFine3, p);
    return 0.25 * sum * glassVisibility(p);
}

@fragment
fn glassForegroundSDFFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let p = window_pixel(position);
    let sum = glassForegroundSDFAt(p + kFine0, p) + glassForegroundSDFAt(p + kFine1, p) +
        glassForegroundSDFAt(p + kFine2, p) + glassForegroundSDFAt(p + kFine3, p);
    return 0.25 * sum * glassVisibility(p);
}
