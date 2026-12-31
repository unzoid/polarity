// The list that Smart Search looks through, made of the few titles in the pictures of the website (web-shots.ts). It has
// the first and simplest layout that `crates/index/src/smart_search` reads: which words a title is described with, and a
// direction for each word.
import { deflateSync } from "node:zlib";
import type { Library } from "./madeUpLibrary";

const SIDES = 64;
const IGNORED = new Set("a an and as at by for from has he her his in is it its of on one that the their them there they this to was where who with".split(" "));

const wordsOf = (text: string) => text.toLowerCase().match(/[a-z0-9]+/g)?.filter((word) => word.length > 1 && !IGNORED.has(word)) ?? [];
/** In the order of `CANONICAL_GENRES`. */
const GENRES = ["Action", "Adventure", "Animation", "Comedy", "Crime", "Documentary", "Drama", "Family", "Fantasy", "History", "Horror", "Music", "Mystery", "Romance", "Sci-Fi", "Thriller", "War", "Western"];
/** The first half of `TONE_AXES`. */
const MOODS = "comforting cozy heartwarming funny dark bleak scary gory violent intense_action slow_burn fast_paced mind_bending psychological romantic family_friendly tearjerker satirical whodunit time_loop single_location heist revenge underdog political_intrigue cyberpunk_steampunk found_family coming_of_age christmas_holiday historical_war survival crowd_pleaser".split(" ");
/** As `bm25_stem_v1` cuts them. */
function stemOf(word: string) {
  if (word.length > 5 && word.endsWith("ies")) return `${word.slice(0, -3)}y`;
  if (word.length > 5 && word.endsWith("ing")) return word.slice(0, -3);
  return word.length > 4 && word.endsWith("s") && !word.endsWith("ss") ? word.slice(0, -1) : word;
}

/** A direction of its own for each word, the same every time. */
function directionOf(word: string) {
  let state = 2166136261;
  for (const letter of word) state = Math.imul(state ^ letter.charCodeAt(0), 16777619);
  return Array.from({ length: SIDES }, () => {
    state = Math.imul(state ^ (state >>> 15), 2246822519) + 0x6d2b79f5;
    return ((state >>> 0) % 2000) / 1000 - 1;
  });
}
const floats = (values: number[]) => Buffer.from(new Float32Array(values).buffer);
const number = (value: number) => {
  const four = Buffer.alloc(4);
  four.writeUInt32LE(value);
  return four;
};
const packed = (value: unknown) => deflateSync(JSON.stringify(value));

export function searchIndex({ movies, shows, anime }: Library) {
  const titles = [...movies, ...shows, ...anime];
  const texts = titles.map((made) => wordsOf(`${made.name} ${made.genres.join(" ")} ${made.overview}`));
  const about = titles.map((made) => ({
    id: made.id, title: made.name, type: made.anime ? "anime" : made.kind, year: made.year, runtime: made.kind === "movie" ? 10 : 48, acclaim: made.rating / 10, notability: 0.5,
    gmask: made.genres.reduce((mask, genre) => (GENRES.includes(genre) ? mask | (1 << GENRES.indexOf(genre)) : mask), 0),
  }));

  const directions: Buffer[] = [];
  const sizes: number[] = [];
  for (const words of texts) {
    const sum = Array.from({ length: SIDES }, () => 0);
    for (const word of words) directionOf(stemOf(word)).forEach((side, i) => (sum[i] += side));
    const long = Math.hypot(...sum);
    const scale = Math.max(...sum.map(Math.abs)) / long / 7;
    const steps = sum.map((side) => Math.round(side / long / scale) + 8);
    directions.push(Buffer.from(Array.from({ length: SIDES / 2 }, (_, i) => (steps[2 * i] << 4) | steps[2 * i + 1])));
    sizes.push(scale);
  }

  const postings: Record<string, number[]> = {};
  texts.forEach((words, i) => {
    const counts = new Map<string, number>();
    for (const word of words.map(stemOf)) counts.set(word, (counts.get(word) ?? 0) + 1);
    for (const [word, count] of counts) (postings[word] ??= []).push(i, count);
  });
  const lengths = texts.map((words) => words.length);

  const known = ["[UNK]", ...new Set(texts.flat())];
  const tokens = Buffer.from(JSON.stringify({ model: { vocab: Object.fromEntries(known.map((word, i) => [word, i])), unk_token: "[UNK]", continuing_subword_prefix: "##" } }));
  const weights = known.flatMap((word, i) => (i ? directionOf(stemOf(word)).map((side) => Math.round(side * 127)) : Array.from({ length: SIDES }, () => 0)));

  const parts = [
    packed(about),
    Buffer.concat([...directions, floats(sizes)]),
    Buffer.from(titles.flatMap(({ moods = [] }) => MOODS.map((mood) => (moods.includes(mood) ? 240 : 0)))),
    packed({ avgdl: lengths.reduce((sum, length) => sum + length, 0) / titles.length, doc_lens: lengths, postings }),
    deflateSync(Buffer.concat([number(tokens.length), tokens, number(known.length), Buffer.from(new Int8Array(weights).buffer), floats(known.map((_, i) => (i ? 1 / 127 : 0)))])),
  ];
  const sides = Buffer.alloc(4);
  sides.writeUInt16LE(SIDES, 0);
  sides.writeUInt16LE(MOODS.length, 2);
  return Buffer.concat([Buffer.from("PSRC"), number(1), number(titles.length), sides, ...parts.map((part) => number(part.length)), ...parts]);
}
