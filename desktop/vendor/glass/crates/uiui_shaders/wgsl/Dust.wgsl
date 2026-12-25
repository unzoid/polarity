// A picture that falls to dust. Each grain is an instance and carries its own piece of the picture.
// The numbers below were measured in films of messages that are deleted in Telegram.

struct Dust {
    /// Where the picture was, in window pixels.
    origin: vec2f,
    size: vec2f,
    /// Pixels to a point.
    scale: f32,
    /// The side of a grain in pixels.
    grain: f32,
    /// How many grains lie beside each other.
    columns: u32,
    seed: u32,
    /// Seconds since it began.
    age: f32,
    opacity: f32,
    first_clip: u32,
    clip_count: u32,
}

@group(0) @binding(0) var dust_picture: texture_2d<f32>;
@group(0) @binding(2) var dust_sampler: sampler;
@group(0) @binding(3) var<storage, read> dust: Dust;

struct Grain {
    @builtin(position) position: vec4f,
    /// The pixel, seen from the middle of the grain.
    @location(0) place: vec2f,
    /// Half of its sides as they are now, and as they were.
    @location(1) @interpolate(flat) sides: vec4f,
    /// The middle of its piece of the picture.
    @location(2) @interpolate(flat) piece: vec2f,
    @location(3) @interpolate(flat) seen: f32,
}

fn scramble(value: u32) -> u32 {
    let state = value * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

/// Four numbers from 0 to 1 that belong to a place.
fn chance(place: vec2i) -> vec4f {
    let at = bitcast<vec2u>(place);
    let first = scramble(at.x + scramble(at.y + scramble(dust.seed)));
    let second = scramble(first);
    let third = scramble(second);
    return vec4f(vec4u(first, second, third, scramble(third)) >> vec4u(8u)) / 16777216.0;
}

/// The same, but close places have numbers that are close.
fn cloud(place: vec2f) -> vec4f {
    let corner = floor(place);
    let part = place - corner;
    let way = part * part * part * (part * (part * 6.0 - 15.0) + 10.0);
    let at = vec2i(corner);
    let above = mix(chance(at), chance(at + vec2i(1, 0)), way.x);
    let below = mix(chance(at + vec2i(0, 1)), chance(at + vec2i(1, 1)), way.x);
    return mix(above, below, way.y);
}

@vertex
fn dust_vertex(@builtin(vertex_index) index: u32, @builtin(instance_index) instance: u32) -> Grain {
    let cell = vec2u(instance % dust.columns, instance / dust.columns);
    let first = vec2f(cell) * dust.grain;
    let last = min(first + dust.grain, dust.size);
    let piece = 0.5 * (first + last);
    let at = piece / dust.scale;
    let own = chance(vec2i(cell));

    // From the left to the right it comes loose, some clouds of grains before others.
    let coarse = cloud(at / 20.0 + 1000.0);
    let fine = cloud(at / 8.7 + 2000.0);
    let early = 0.65 * coarse.x + 0.35 * fine.x;
    let start = max(0.16 * piece.x / dust.size.x + 0.19 * early + 0.07 * own.x - 0.127, 0.0);
    let age = max(dust.age - start, 0.0);

    // Each goes its own way, a current takes along what is close to each other, and all of it rises.
    let angle = 6.2831853 * own.y;
    let speed = 33.0 * sqrt(own.z) * vec2f(cos(angle), sin(angle)) + 34.0 * (coarse.yz - 0.5);
    let gone = speed * age * age / (age + 0.05);
    let rise = 50.0 * age - 33.3 * (1.0 - exp(-1.5 * age));

    // They get smaller, and in the end one after the other is gone.
    let small = mix(1.0, 0.42, smoothstep(0.37, 0.8, dust.age + 0.12 * (0.5 - own.w)));
    let seen = 1.0 - saturate((dust.age - 1.17 - 1.06 * own.w) / 0.1);

    let whole = 0.5 * (last - first);
    let sides = whole * small;
    let corner = vec2f(f32(index & 1u), f32((index >> 1u) & 1u)) * 2.0 - 1.0;
    // Half a pixel more on every side for the soft edge.
    let place = corner * (sides + 0.5);
    let middle = dust.origin + piece + (gone - vec2f(0.0, rise)) * dust.scale;
    var position = target_position(middle + place);
    if (seen <= 0.0) {
        position = vec4f(2.0, 2.0, 0.0, 1.0);
    }
    return Grain(position, place, vec4f(sides, whole), piece, seen);
}

@fragment
fn dust_fragment(in: Grain) -> @location(0) vec4f {
    let covered = saturate(min(in.place + 0.5, in.sides.xy) - max(in.place - 0.5, -in.sides.xy));
    let clipped = clip_coverage(window_pixel(in.position), dust.first_clip, dust.clip_count);
    let within = max(in.sides.zw - 0.5, vec2f(0.0));
    let texel = in.piece + clamp(in.place * in.sides.zw / in.sides.xy, -within, within);
    let color = textureSampleLevel(dust_picture, dust_sampler, texel / vec2f(textureDimensions(dust_picture)), 0.0);
    return color * (covered.x * covered.y * in.seen * dust.opacity * clipped);
}
