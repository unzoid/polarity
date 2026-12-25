// Draws the pictures of made-up titles for the README, so that none of them shows a real film.
import { deflateSync } from "node:zlib";

type Rgb = [number, number, number];
export type Scene = "ridges" | "sea" | "city" | "dunes" | "forest" | "planet";
/** From above to the horizon, then the light, and what is nearest. */
export type Palette = [sky: string, low: string, light: string, near: string];

const rgb = (hex: string): Rgb => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16)) as Rgb;
const clamp = (n: number, low = 0, high = 1) => Math.min(high, Math.max(low, n));
const ease = (t: number) => t * t * (3 - 2 * t);

/** The same numbers for the same seed, every time. */
function dice(seed: number) {
  let state = (seed * 2654435761) >>> 0 || 1;
  return () => {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    return (state >>> 0) / 2 ** 32;
  };
}

/** A line that goes up and down between 0 and 1. */
function waves(roll: () => number, octaves: number, roughness = 0.5) {
  const layers = Array.from({ length: octaves }, () => Array.from({ length: 512 }, roll));
  const whole = layers.reduce((sum, _, i) => sum + roughness ** i, 0);
  return (x: number) => {
    let sum = 0;
    for (const [i, points] of layers.entries()) {
      const at = x * 2 ** i;
      const [from, part] = [Math.floor(at), at - Math.floor(at)];
      const [a, b] = [points[from & 511], points[(from + 1) & 511]];
      sum += (a + (b - a) * ease(part)) * roughness ** i;
    }
    return sum / whole;
  };
}

export function draw(scene: Scene, seed: number, palette: Palette, width: number, height: number): Buffer {
  const roll = dice(seed);
  const [sky, low, light, near] = palette.map(rgb);
  const pixels = new Float32Array(width * height * 3);
  const blend = (x: number, y: number, [r, g, b]: Rgb, amount: number) => {
    const at = (y * width + x) * 3;
    pixels[at] += (r - pixels[at]) * amount;
    pixels[at + 1] += (g - pixels[at + 1]) * amount;
    pixels[at + 2] += (b - pixels[at + 2]) * amount;
  };
  const mixed = (a: Rgb, b: Rgb, t: number): Rgb => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
  /** Fills all below a line, and fades towards `foot` further down. */
  const ground = (top: (x: number) => number, color: Rgb, foot = color, deep = height * 0.5) => {
    for (let x = 0; x < width; x++) {
      const line = top(x);
      for (let y = Math.max(0, Math.floor(line)); y < height; y++) blend(x, y, mixed(color, foot, clamp((y - line) / deep)), clamp(y + 1 - line));
    }
  };

  const horizon = height * (scene === "sea" ? 0.62 : scene === "planet" ? 1.1 : 0.72);
  const sun = { x: width * (0.52 + roll() * 0.34), y: horizon * (0.42 + roll() * 0.34), r: height * (0.05 + roll() * 0.06) };
  for (let y = 0; y < height; y++) {
    const base = mixed(sky, low, ease(clamp(y / horizon)));
    for (let x = 0; x < width; x++) {
      blend(x, y, base, 1);
      const far = Math.hypot(x - sun.x, y - sun.y);
      blend(x, y, light, scene === "planet" ? 0 : 0.55 * Math.exp(-far / (height * 0.26)) + clamp(sun.r - far + 0.5));
    }
  }

  if (scene === "ridges" || scene === "forest") {
    const layers = 5;
    for (let i = 0; i < layers; i++) {
      const depth = (i + 1) / layers;
      const line = waves(roll, scene === "ridges" ? 7 : 3, scene === "ridges" ? 0.47 : 0.5);
      const zoom = (scene === "ridges" ? 3.4 : 2) / width;
      const hill = (x: number) => horizon - height * (0.36 - 0.46 * depth) - (line(x * zoom + i * 40) - 0.35) * height * (0.5 - 0.2 * depth);
      const trees = scene === "ridges" ? [] : Array.from({ length: Math.round(110 - 66 * depth) }, () => ({ x: roll() * width, h: height * (0.12 + 0.3 * depth) * (0.6 + 0.6 * roll()) }));
      const tops = Float32Array.from({ length: width }, (_, x) => hill(x));
      for (const tree of trees) {
        const half = tree.h * 0.21;
        const foot = hill(clamp(tree.x, 0, width - 1)) + tree.h * 0.55;
        for (let x = Math.max(0, Math.ceil(tree.x - half)); x < Math.min(width, tree.x + half); x++) {
          const step = (Math.abs(x - tree.x) / half) * 8;
          tops[x] = Math.min(tops[x], foot - tree.h * (1 - (Math.floor(step) + (step % 1) * 0.7) / 8));
        }
      }
      const color = mixed(mixed(low, near, 0.18), near, depth ** 1.25);
      ground((x) => tops[x], color, mixed(color, low, 0.5 * (1 - depth)), height * 0.32);
    }
  }
  if (scene === "sea") {
    const island = waves(roll, 6, 0.5);
    const from = roll() * 0.3 - 0.1;
    ground((x) => {
      const part = clamp((x / width - from) / 0.5);
      return horizon + 2 - Math.sin(part * Math.PI) ** 0.8 * height * (0.05 + 0.2 * island(x * 0.006));
    }, mixed(low, near, 0.62), mixed(low, near, 0.8));
    const ripple = waves(roll, 4, 0.7);
    for (let y = Math.floor(horizon); y < height; y++) {
      const depth = (y - horizon) / (height - horizon);
      const water = mixed(mixed(low, near, 0.3), near, ease(depth));
      for (let x = 0; x < width; x++) {
        const wave = ripple(x * (0.012 / (0.12 + depth)) + y * 7.3);
        blend(x, y, mixed(water, low, 0.24 * wave * (1 - depth)), 1);
        const path = Math.exp(-(((x - sun.x) / (sun.r * (1.1 + depth * 3.2))) ** 2));
        blend(x, y, light, path * clamp((wave - 0.42) * 5) * (0.85 - 0.45 * depth));
      }
    }
  }
  if (scene === "dunes") {
    for (let i = 0; i < 5; i++) {
      const depth = (i + 1) / 5;
      const line = waves(roll, 2, 0.35);
      const crest = (x: number) => horizon - height * (0.05 - 0.27 * depth) - line(x * (2.1 / width) + i * 9) ** 2 * height * 0.3;
      const way = sun.x > width / 2 ? 1 : -1;
      const lit = mixed(mixed(low, near, 0.12 + 0.3 * depth), light, 0.22 * (1 - depth));
      const shade = mixed(low, near, 0.32 + 0.62 * depth);
      for (let x = 0; x < width; x++) {
        const top = crest(x);
        const side = mixed(shade, lit, ease(clamp(0.5 + way * (crest(x + 4) - crest(x - 4)) * 0.45)));
        for (let y = Math.max(0, Math.floor(top)); y < height; y++) blend(x, y, mixed(side, shade, clamp((y - top) / (height * 0.26))), clamp(y + 1 - top));
      }
    }
  }
  if (scene === "city") {
    for (let i = 0; i < 4; i++) {
      const depth = (i + 1) / 4;
      const color = mixed(low, near, 0.25 + 0.75 * depth);
      for (let x = -roll() * 60; x < width; ) {
        const wide = Math.round(height * (0.045 + 0.075 * depth) * (0.6 + roll()));
        const top = Math.round(horizon - height * (0.5 - 0.42 * depth) * (0.25 + roll()) + height * 0.16 * depth);
        const [from, to] = [Math.max(0, Math.round(x)), Math.min(width, Math.round(x) + wide)];
        const pane = Math.round(3 + 5 * depth);
        const isLit = new Map<number, boolean>();
        for (let y = Math.max(0, top); y < height; y++)
          for (let at = from; at < to; at++) {
            blend(at, y, mixed(color, low, 0.4 * (1 - depth) * clamp((y - top) / (height * 0.4))), 1);
            const [column, row] = [Math.floor((at - Math.round(x)) / pane), Math.floor((y - top) / pane)];
            if (i < 1 || column % 2 !== 1 || row % 3 !== 1 || at >= to - pane) continue;
            const key = column * 1000 + row;
            if (!isLit.has(key)) isLit.set(key, roll() < 0.34);
            if (isLit.get(key)) blend(at, y, light, 0.3 + 0.5 * depth);
          }
        x += wide + (roll() < 0.3 ? roll() * 24 : 0);
      }
    }
  }
  if (scene === "planet") {
    for (let i = 0; i < 700; i++) blend(Math.floor(roll() * width), Math.floor(roll() * height), light, roll() ** 3);
    const globe = { x: width * (0.62 + roll() * 0.2), y: height * (1.02 + roll() * 0.2), r: height * (0.74 + roll() * 0.16) };
    const bands = waves(roll, 5, 0.55);
    for (let y = 0; y < height; y++)
      for (let x = 0; x < width; x++) {
        const [dx, dy] = [(x - globe.x) / globe.r, (y - globe.y) / globe.r];
        const far = Math.hypot(dx, dy);
        blend(x, y, light, 0.42 * Math.exp(-Math.max(0, far - 1) * 16) * clamp(0.3 - dx * 0.5 - dy * 0.6));
        if (far > 1 + 1 / globe.r) continue;
        const up = Math.sqrt(Math.max(0, 1 - far * far));
        const day = clamp(-0.55 * dx - 0.62 * dy + 0.4 * up - 0.12);
        const surface = mixed(low, light, 0.55 * bands(dy * 5 + dx * 0.9 + bands(dx * 3 + 20) * 0.8 + 60));
        blend(x, y, mixed(near, surface, day ** 0.8), clamp((1 - far) * globe.r + 0.5));
      }
  }

  // Smooth colours show stripes without a little noise.
  const lines = Buffer.alloc((width * 3 + 1) * height);
  for (let y = 0; y < height; y++)
    for (let i = 0; i < width * 3; i++) lines[y * (width * 3 + 1) + 1 + i] = clamp(pixels[y * width * 3 + i] + (roll() - 0.5) * 5, 0, 255);
  return png(lines, width, height);
}

/** `lines` are the rows of a picture, each after a byte that is 0. */
function png(lines: Buffer, width: number, height: number): Buffer {
  const part = (name: string, bytes: Buffer) => {
    const [length, end] = [Buffer.alloc(4), Buffer.alloc(4)];
    const named = Buffer.concat([Buffer.from(name, "latin1"), bytes]);
    length.writeUInt32BE(bytes.length);
    end.writeUInt32BE(Bun.hash.crc32(named) as number);
    return Buffer.concat([length, named, end]);
  };
  const about = Buffer.alloc(13);
  about.writeUInt32BE(width, 0);
  about.writeUInt32BE(height, 4);
  about.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), part("IHDR", about), part("IDAT", deflateSync(lines, { level: 1 })), part("IEND", Buffer.alloc(0))]);
}
