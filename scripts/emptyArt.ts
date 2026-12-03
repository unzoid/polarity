/**
 * The empty states' illustrations (components/ui/EmptyArt.tsx): small isometric line drawings, built here from 3D
 * geometry (boxes, panels, a cylinder, hinges) and projected, so every edge and angle is exact. Writes
 * src/components/ui/emptyArt.generated.ts; run `bun scripts/emptyArt.ts` after changing a scene.
 *
 * Each face is a path with a class saying how it's shaded (empty-scene.css colours them for the scheme): `t` faces
 * up, `l` and `r` the two sides toward us, `f` a recessed surface, `s` a screen, `a` the accent, and `d`/`g` are
 * detail and glare lines with no fill.
 */
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

type V = [number, number, number];
type Shade = "t" | "l" | "r" | "f" | "s" | "a" | "d" | "g";
type Item = { kind: "poly" | "line"; cls: Shade; pts: V[] };

const COS = Math.cos(Math.PI / 6);
const SIN = Math.sin(Math.PI / 6);
const proj = ([x, y, z]: V): [number, number] => [(x - y) * COS, (x + y) * SIN - z];
const sub = (a: V, b: V): V => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const cross = (a: V, b: V): V => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const dot = (a: V, b: V) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const unit = (a: V): V => {
  const l = Math.hypot(...a) || 1;
  return [a[0] / l, a[1] / l, a[2] / l];
};
/** Toward the viewer: faces whose normal points this way are seen. */
const VIEW = unit([1, 1, 1]);
const depth = (pts: V[]) => pts.reduce((n, p) => n + p[0] + p[1] + p[2], 0) / pts.length;

function rot(p: V, axis: "x" | "y" | "z", deg: number, about: V = [0, 0, 0]): V {
  let [x, y, z] = sub(p, about);
  const c = Math.cos((deg * Math.PI) / 180);
  const s = Math.sin((deg * Math.PI) / 180);
  if (axis === "x") [y, z] = [y * c - z * s, y * s + z * c];
  else if (axis === "y") [x, z] = [x * c + z * s, -x * s + z * c];
  else [x, y] = [x * c - y * s, x * s + y * c];
  return [x + about[0], y + about[1], z + about[2]];
}

class Scene {
  items: Item[] = [];
  /** A flat polygon, shaded by the way it faces unless `cls` says. Skipped when it faces away, unless `always`. */
  face(pts: V[], cls?: Shade, always = false) {
    const n = unit(cross(sub(pts[1], pts[0]), sub(pts[2], pts[0])));
    if (!always && dot(n, VIEW) <= 1e-6) return;
    const shade: Shade = cls ?? (Math.abs(n[2]) > 0.7 ? "t" : Math.abs(n[1]) >= Math.abs(n[0]) ? "l" : "r");
    this.items.push({ kind: "poly", cls: shade, pts });
  }
  /** A box from (x, y, z), `w` along x, `d` along y, `h` up, moved by `tf`: its seen faces, far ones first. */
  box(x: number, y: number, z: number, w: number, d: number, h: number, tf?: (p: V) => V, cls?: Shade) {
    let v: V[] = [
      [x, y, z],
      [x + w, y, z],
      [x + w, y + d, z],
      [x, y + d, z],
      [x, y, z + h],
      [x + w, y, z + h],
      [x + w, y + d, z + h],
      [x, y + d, z + h],
    ];
    if (tf) v = v.map(tf);
    const quads = [
      [4, 5, 6, 7],
      [3, 2, 1, 0],
      [0, 1, 5, 4],
      [1, 2, 6, 5],
      [2, 3, 7, 6],
      [3, 0, 4, 7],
    ].map((f) => f.map((i) => v[i]));
    const seen = quads.filter((pts) => dot(unit(cross(sub(pts[1], pts[0]), sub(pts[2], pts[0]))), VIEW) > 1e-6);
    seen.sort((a, b) => depth(a) - depth(b));
    for (const pts of seen) this.face(pts, cls, true);
  }
  line(pts: V[], cls: Shade = "d") {
    this.items.push({ kind: "line", cls, pts });
  }
  /** An upright cylinder: its outline and top, without facets. */
  cylinder(cx: number, cy: number, z: number, r: number, h: number, n = 48) {
    const top: V[] = Array.from({ length: n }, (_, i) => [cx + r * Math.cos((2 * Math.PI * i) / n), cy + r * Math.sin((2 * Math.PI * i) / n), z + h]);
    const xs = top.map((p) => proj(p)[0]);
    const lo = xs.indexOf(Math.min(...xs));
    const hi = xs.indexOf(Math.max(...xs));
    const walk = (step: number) => {
      const out = [hi];
      for (let i = hi; i !== lo; ) out.push((i = (i + step + n) % n));
      return out;
    };
    const [a, b] = [walk(1), walk(-1)];
    const near = depth(a.map((i) => top[i])) > depth(b.map((i) => top[i])) ? a : b;
    const side: V[] = [...near.map((i): V => [top[i][0], top[i][1], z]), ...[...near].reverse().map((i) => top[i])];
    this.items.push({ kind: "poly", cls: "r", pts: side }, { kind: "poly", cls: "t", pts: top });
  }
  /** Paths in a box fitted to the drawing, with `pad` around it. */
  paths(pad = 4) {
    const all = this.items.flatMap((it) => it.pts.map(proj));
    const minX = Math.min(...all.map((p) => p[0])) - pad;
    const minY = Math.min(...all.map((p) => p[1])) - pad;
    const w = Math.max(...all.map((p) => p[0])) - minX + pad;
    const h = Math.max(...all.map((p) => p[1])) - minY + pad;
    const r = (n: number) => Math.round(n * 10) / 10;
    const paths = this.items.map((it): [Shade, string] => {
      const d = it.pts.map((p, i) => `${i ? "L" : "M"}${r(proj(p)[0] - minX)} ${r(proj(p)[1] - minY)}`).join("");
      return [it.cls, it.kind === "poly" ? `${d}Z` : d];
    });
    return { w: r(w), h: r(h), paths };
  }
}

/** Downloads: an empty box, its lid open. */
function box() {
  const s = new Scene();
  const [W, D, H, T] = [80, 112, 32, 3];
  // The lid, a shallow tray hinged on the back-left top edge (x = 0), opened just past upright.
  const tf = (p: V) => rot(p, "y", -104, [0, 0, H]);
  const [LW, LD, LH] = [W + 2, D + 2, 7];
  s.box(-1, -1, H, LW, LD, LH, tf);
  const lip: V[] = [
    [4, 4, H],
    [LW - 6, 4, H],
    [LW - 6, LD - 6, H],
    [4, LD - 6, H],
    [4, 4, H],
  ];
  s.line(lip.map(tf));
  // The far walls (their insides), the floor, then the near walls.
  s.box(0, 0, 0, T, D, H);
  s.box(0, 0, 0, W, T, H);
  s.face(
    [
      [T, T, T],
      [W, T, T],
      [W, D, T],
      [T, D, T],
    ],
    "f",
    true,
  );
  s.box(0, D - T, 0, W, T, H);
  s.box(W - T, 0, 0, T, D, H);
  return s;
}

/** My List: a bookcase, nearly empty. */
function shelf() {
  const s = new Scene();
  const [W, D, H, T] = [120, 34, 120, 4];
  s.box(0, 0, 0, W, 3, H);
  s.box(0, 0, 0, T, D, H);
  for (const z of [0, 58, H - T]) s.box(T, 3, z, W - 2 * T, D - 3, T);
  // Two books standing and one leaning on them, on the lower board.
  const base = T;
  s.box(14, 10, base, 7, 22, 40);
  s.box(22, 10, base, 6, 22, 36);
  s.box(40, 10, base, 6, 22, 38, (p) => rot(p, "y", -17, [40, 0, base]));
  // And one small thing on the middle board.
  s.cylinder(84, 18, 58 + T, 8, 14);
  s.box(W - T, 0, 0, T, D, H);
  return s;
}

/** Watched: a TV on a low cabinet. */
function tv() {
  const s = new Scene();
  const [CW, CD, CH] = [138, 40, 30];
  for (const [x, y] of [
    [6, CD - 6],
    [CW - 10, CD - 6],
    [CW - 10, 4],
  ])
    s.box(x, y, 0, 4, 4, 6);
  s.box(0, 0, 6, CW, CD, CH);
  for (const [x0, x1] of [
    [6, 66],
    [72, CW - 6],
  ]) {
    s.line([
      [x0, CD, 11],
      [x1, CD, 11],
      [x1, CD, 6 + CH - 5],
      [x0, CD, 6 + CH - 5],
      [x0, CD, 11],
    ]);
    const mid = (x0 + x1) / 2;
    s.line([
      [mid - 8, CD, 6 + CH - 11],
      [mid + 8, CD, 6 + CH - 11],
    ]);
  }
  const top = 6 + CH;
  s.box(46, 12, top, 46, 16, 2);
  s.box(66, 18, top + 2, 6, 3, 10);
  const [TX, TY, TW, TD, TZ, TH, B] = [6, 20, 126, 4, top + 10, 74, 3.5];
  s.box(TX, TY, TZ, TW, TD, TH);
  s.face(
    [
      [TX + B, TY + TD, TZ + B],
      [TX + TW - B, TY + TD, TZ + B],
      [TX + TW - B, TY + TD, TZ + TH - B],
      [TX + B, TY + TD, TZ + TH - B],
    ],
    "s",
    true,
  );
  s.line(
    [
      [TX + TW - 34, TY + TD, TZ + TH - B],
      [TX + TW - 58, TY + TD, TZ + B],
    ],
    "g",
  );
  s.line(
    [
      [TX + TW - 24, TY + TD, TZ + TH - B],
      [TX + TW - 40, TY + TD, TZ + B + 18],
    ],
    "g",
  );
  s.box(100, 26, top, 22, 6, 2, (p) => rot(p, "z", 24, [111, 29, top]));
  return s;
}

/** Playlists: a fanned stack of cards, the top one with a picture and two lines of title. */
function cards() {
  const s = new Scene();
  const [W, D, T, M] = [78, 112, 3, 8];
  [-16, -4, 9].forEach((deg, i) => {
    const z = i * (T + 2);
    const x = i * 5;
    const tf = (p: V) => rot(p, "z", deg, [W / 2 + x, D / 2, z]);
    s.box(x, 0, z, W, D, T, tf);
    if (i < 2) return;
    const art: V[] = [
      [x + M, M, z + T],
      [x + W - M, M, z + T],
      [x + W - M, D - 34, z + T],
      [x + M, D - 34, z + T],
    ];
    s.face(art.map(tf), "f", true);
    s.line([tf([x + M, D - 24, z + T]), tf([x + W - M, D - 24, z + T])]);
    s.line([tf([x + M, D - 15, z + T]), tf([x + W - M - 28, D - 15, z + T])]);
  });
  return s;
}

/** Calendar: a desk calendar, one day marked. */
function calendar() {
  const s = new Scene();
  const W = 100;
  const [frontY, backY, topY, topZ] = [46, 6, 26, 74];
  s.face(
    [
      [0, backY, 0],
      [W, backY, 0],
      [W, topY, topZ],
      [0, topY, topZ],
    ],
    "r",
    true,
  );
  const on = (u: number, v: number): V => [u * W, frontY + (topY - frontY) * v, topZ * v];
  s.face([on(0, 0), on(1, 0), on(1, 1), on(0, 1)], "t", true);
  s.face([on(0.06, 0.78), on(0.94, 0.78), on(0.94, 0.92), on(0.06, 0.92)], "f", true);
  const [cols, rows, u0, u1, v0, v1] = [6, 4, 0.06, 0.94, 0.08, 0.7];
  for (let c = 0; c <= cols; c++) {
    const u = u0 + ((u1 - u0) * c) / cols;
    s.line([on(u, v0), on(u, v1)]);
  }
  for (let r = 0; r <= rows; r++) {
    const v = v0 + ((v1 - v0) * r) / rows;
    s.line([on(u0, v), on(u1, v)]);
  }
  const [du, dv, gu, gv] = [(u1 - u0) / cols, (v1 - v0) / rows, 0.012, 0.012];
  const [cu, cv] = [3, 2];
  s.face(
    [
      on(u0 + du * cu + gu, v0 + dv * cv + gv),
      on(u0 + du * (cu + 1) - gu, v0 + dv * cv + gv),
      on(u0 + du * (cu + 1) - gu, v0 + dv * (cv + 1) - gv),
      on(u0 + du * cu + gu, v0 + dv * (cv + 1) - gv),
    ],
    "a",
    true,
  );
  for (const x of [22, 40, 60, 78])
    s.line([
      [x - 2, topY + 2, topZ - 4],
      [x - 2, topY + 1, topZ + 5],
      [x + 2, topY - 1, topZ + 5],
      [x + 2, topY - 2, topZ - 4],
    ]);
  return s;
}

export const SCENES = { box, shelf, tv, cards, calendar };

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const art = Object.fromEntries(Object.entries(SCENES).map(([name, make]) => [name, make().paths()]));
  const out = `// Written by scripts/emptyArt.ts: run \`bun scripts/emptyArt.ts\` to change it.
export const EMPTY_ART = ${JSON.stringify(art)} as const;
`;
  writeFileSync(new URL("../src/components/ui/emptyArt.generated.ts", import.meta.url), out);
  console.log(Object.entries(art).map(([n, a]) => `${n} ${a.w}x${a.h}, ${a.paths.length} paths`).join("\n"));
}
