import { getPrefs, type SoundPack } from "../lib/settings";
import { isTvMode } from "./tvMode";

export type Sound = "move" | "select" | "back" | "edge" | "startup";
let ctx: AudioContext | null = null;
let out: GainNode | null = null;

function audio() {
  if (!ctx) {
    ctx = new AudioContext();
    (out = ctx.createGain()).connect(ctx.destination);
  }
  if (ctx.state === "suspended") void ctx.resume();
  return { ctx, out: out! };
}

function rng(seed: number) {
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 2147483648 - 1;
  };
}

type FilterType = "lowpass" | "bandpass" | "highpass";
type Mode = [ratio: number, amp: number, decay: number];

function biquad(buf: Float32Array, sr: number, type: FilterType, freq: number, q: number) {
  const w = (2 * Math.PI * Math.min(freq, sr * 0.45)) / sr;
  const cos = Math.cos(w), alpha = Math.sin(w) / (2 * q);
  const [b0, b1, b2] = type === "lowpass" ? [(1 - cos) / 2, 1 - cos, (1 - cos) / 2] : type === "highpass" ? [(1 + cos) / 2, -(1 + cos), (1 + cos) / 2] : [alpha, 0, -alpha];
  const a0 = 1 + alpha, a1 = -2 * cos, a2 = 1 - alpha;
  for (let i = 0, x1 = 0, x2 = 0, y1 = 0, y2 = 0; i < buf.length; i++) {
    const x = buf[i], y = (b0 * x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2) / a0;
    x2 = x1; x1 = x; y2 = y1; y1 = y; buf[i] = y;
  }
}

function modes(buf: Float32Array, sr: number, f: number, partials: Mode[], { at = 0, amp = 1, attack = 0.0015 } = {}) {
  const start = Math.floor(at * sr);
  for (const [ratio, a, decay] of partials) {
    const hz = f * ratio;
    if (hz >= sr / 2) continue;
    for (let i = start; i < buf.length; i++) {
      const t = (i - start) / sr, env = Math.exp(-t / decay) * Math.min(1, t / attack);
      if (env < 1e-4 && t > attack) break;
      buf[i] += amp * a * env * Math.sin(2 * Math.PI * hz * t);
    }
  }
}

function strike(buf: Float32Array, sr: number, { at = 0, amp = 1, decay = 0.004, type = "bandpass" as FilterType, freq = 3000, q = 0.8, seed = 1 } = {}) {
  const len = Math.min(buf.length, Math.ceil(decay * 8 * sr)), n = new Float32Array(len), r = rng(seed);
  for (let i = 0; i < len; i++) n[i] = r() * Math.exp(-i / sr / decay) * Math.min(1, i / (0.0005 * sr));
  biquad(n, sr, type, freq, q);
  const start = Math.floor(at * sr);
  for (let i = 0; i < len && start + i < buf.length; i++) buf[start + i] += amp * n[i];
}

function pluck(buf: Float32Array, sr: number, f: number, { at = 0, amp = 1, decay = 0.2, tone = 0.5, seed = 7 } = {}) {
  const period = Math.max(2, Math.round(sr / f)), ring = new Float32Array(period), r = rng(seed);
  for (let i = 0, prev = 0; i < period; i++) ring[i] = prev = prev + tone * (r() - prev);
  const start = Math.floor(at * sr);
  for (let i = start, idx = 0; i < buf.length; i++) {
    const t = (i - start) / sr, next = (idx + 1) % period, y = ring[idx];
    ring[idx] = 0.5 * (y + ring[next]) * 0.996;
    idx = next;
    buf[i] += amp * y * Math.exp(-t / decay) * Math.min(1, t / 0.001);
  }
}

function glide(buf: Float32Array, sr: number, from: number, to: number, dur: number, { at = 0, amp = 1 } = {}) {
  const start = Math.floor(at * sr), end = Math.min(buf.length, start + Math.floor(dur * sr));
  for (let i = start, phase = 0; i < end; i++) {
    const t = (i - start) / sr;
    phase += (2 * Math.PI * from * Math.pow(to / from, t / dur)) / sr;
    buf[i] += amp * (t < 0.004 ? t / 0.004 : Math.pow(1e-4, (t - 0.004) / (dur - 0.004))) * Math.sin(phase);
  }
}

function swell(buf: Float32Array, sr: number, f: number, { at = 0, amp = 1, attack = 0.01, decay = 0.1, octave = 0.15, octaveDecay = 1, glide: gl = 0 } = {}) {
  const start = Math.floor(at * sr);
  for (const [ratio, a, d] of [[1, 1, decay], [2, octave, decay * octaveDecay]]) {
    if (!a) continue;
    for (let i = start, phase = 0; i < buf.length; i++) {
      const t = (i - start) / sr;
      const env = t < attack ? Math.sin((Math.PI / 2) * (t / attack)) ** 2 : Math.exp(-(t - attack) / d);
      if (t > attack && env < 1e-4) break;
      phase += (2 * Math.PI * f * ratio * (1 - gl * Math.exp(-t / 0.012))) / sr;
      buf[i] += amp * a * env * Math.sin(phase);
    }
  }
}

function pad(buf: Float32Array, sr: number, f: number, { at = 0, amp = 1, attack = 1, hold = 0, release = 1.5, detune = 5, partials = [[1, 1], [2, 0.16], [3, 0.04]] } = {}) {
  const start = Math.floor(at * sr), end = Math.min(buf.length, start + Math.floor((attack + hold + release) * sr));
  const env = new Float32Array(Math.max(0, end - start));
  for (let i = 0; i < env.length; i++) {
    const t = i / sr;
    env[i] = 0.5 * amp * (t < attack ? Math.sin((Math.PI / 2) * (t / attack)) ** 2 : t < attack + hold ? 1 : Math.cos((Math.PI / 2) * Math.min(1, (t - attack - hold) / release)) ** 2);
  }
  for (const cents of [-detune, detune]) {
    for (const [ratio, a] of partials) {
      const w = (2 * Math.PI * f * ratio * 2 ** (cents / 1200)) / sr;
      if (w >= Math.PI * 0.9) continue;
      const k = 2 * Math.cos(w);
      for (let i = start, y1 = Math.sin(-w), y2 = Math.sin(-2 * w); i < end; i++) {
        const y = k * y1 - y2;
        y2 = y1; y1 = y; buf[i] += a * env[i - start] * y;
      }
    }
  }
}

function space(buf: Float32Array, sr: number, { mix = 0.3, t60 = 1, damp = 0.35 } = {}) {
  const wet = new Float32Array(buf.length);
  for (const d of [0.0297, 0.0371, 0.0411, 0.0437]) {
    const line = new Float32Array(Math.round(d * sr)), g = 10 ** ((-3 * d) / t60);
    for (let i = 0, j = 0, lp = 0; i < buf.length; i++, j = (j + 1) % line.length) {
      const y = line[j];
      lp = (1 - damp) * y + damp * lp;
      line[j] = buf[i] + g * lp;
      wet[i] += y / 4;
    }
  }
  for (const d of [0.005, 0.0017]) {
    const line = new Float32Array(Math.round(d * sr));
    for (let i = 0, j = 0; i < wet.length; i++, j = (j + 1) % line.length) {
      const x = wet[i], y = line[j] - 0.7 * x;
      line[j] = x + 0.7 * y;
      wet[i] = y;
    }
  }
  for (let i = 0; i < buf.length; i++) buf[i] += mix * wet[i];
}

type Voice = [dur: number, peak: number, draw: (buf: Float32Array, sr: number) => void];
type Pack = Record<Exclude<Sound, "startup">, Voice> & { startup?: Voice };

const N = { Ab1: 51.91, Db2: 69.3, Eb2: 77.78, F2: 87.31, Ab2: 103.83, Db3: 138.59, Eb3: 155.56, F3: 174.61, Gb3: 185, Ab3: 207.65, Bb3: 233.08, C4: 261.63, Db4: 277.18, Eb4: 311.13, F4: 349.23, Gb4: 369.99, Ab4: 415.3, Db5: 554.37, Eb5: 622.25, Ab5: 830.61 };
const WOOD: Mode[] = [[1, 1, 0.014], [2.57, 0.35, 0.007], [4.07, 0.12, 0.004]];
const marimba = (d: number): Mode[] => [[1, 1, d], [3.93, 0.22, d * 0.25], [9.2, 0.06, d * 0.08]];
const glass = (d: number): Mode[] => [[1, 1, d], [2.756, 0.28, d * 0.4], [5.404, 0.1, d * 0.18], [8.933, 0.04, d * 0.1]];
const swellChord = (b: Float32Array, sr: number, notes: [number, number][], opts: Parameters<typeof swell>[3]) => notes.forEach(([f, amp]) => swell(b, sr, f, { ...opts, amp }));

const PACKS: Record<SoundPack, Pack> = {
  ambient: {
    move: [0.32, 0.08, (b, sr) => (swell(b, sr, N.F4, { attack: 0.009, decay: 0.035, octave: 0.45, octaveDecay: 1.5, glide: 0.02 }), space(b, sr, { mix: 0.22, t60: 0.3 }))],
    select: [1.3, 0.12, (b, sr) => (swellChord(b, sr, [[N.Ab4, 1], [N.Db5, 0.55], [N.Eb5, 0.4]], { attack: 0.05, decay: 0.12, octave: 0.06 }), swellChord(b, sr, [[N.Ab3, 1], [N.Db4, 0.7], [N.Eb4, 0.45]], { at: 0.07, attack: 0.04, decay: 0.3, octave: 0.1 }), space(b, sr, { mix: 0.3, t60: 0.9 }))],
    back: [1.1, 0.1, (b, sr) => (swellChord(b, sr, [[N.Db5, 0.55], [N.Gb4, 1]], { attack: 0.04, decay: 0.09, octave: 0.06 }), swellChord(b, sr, [[N.Gb3, 1], [N.Ab3, 0.35], [N.Db4, 0.6]], { at: 0.06, attack: 0.035, decay: 0.24, octave: 0.1 }), space(b, sr, { mix: 0.3, t60: 0.8 }))],
    edge: [0.3, 0.11, (b, sr) => (swell(b, sr, N.Db3, { attack: 0.006, decay: 0.05, octave: 0.3, glide: -0.04 }), swell(b, sr, N.Ab3, { amp: 0.2, attack: 0.006, decay: 0.035, octave: 0 }), space(b, sr, { mix: 0.15, t60: 0.25 }))],
    startup: [9, 0.14, (b, sr) => {
      const chord = (at: number, notes: [number, number][], attack: number, hold: number, release: number) => notes.forEach(([f, amp]) => pad(b, sr, f, { at, amp, attack, hold, release }));
      chord(0, [[N.F2, 0.7], [N.F3, 1], [N.C4, 0.6], [N.F4, 0.45]], 1.4, 0.5, 1.8);
      chord(0.5, [[N.Bb3, 0.35]], 1.2, 0.3, 1.6);
      chord(1.9, [[N.Db2, 0.7], [N.Db3, 0.8], [N.F3, 0.7], [N.Ab3, 0.6], [N.C4, 0.45]], 1.2, 0.5, 1.8);
      chord(3.6, [[N.Ab1, 0.5], [N.Ab2, 0.6], [N.Eb3, 0.8], [N.Ab3, 0.75], [N.Bb3, 0.45], [N.Eb4, 0.5]], 1.3, 0.9, 2.6);
      chord(4.2, [[N.Ab4, 0.18], [N.Eb5, 0.1], [N.Ab5, 0.05]], 1.2, 0.6, 2.2);
      space(b, sr, { mix: 0.45, t60: 2.4, damp: 0.5 });
    }],
  },
  soft: {
    move: [0.05, 0.11, (b, sr) => (strike(b, sr, { freq: 2600, q: 0.9, decay: 0.003, seed: 3 }), modes(b, sr, 1450, [[1, 0.35, 0.01]]))],
    select: [0.12, 0.17, (b, sr) => (strike(b, sr, { type: "lowpass", freq: 2200, q: 0.7, decay: 0.005, amp: 0.8, seed: 5 }), modes(b, sr, 520, [[1, 1, 0.03], [2.9, 0.25, 0.01]]))],
    back: [0.1, 0.14, (b, sr) => (strike(b, sr, { type: "lowpass", freq: 1500, q: 0.7, decay: 0.005, amp: 0.8, seed: 9 }), modes(b, sr, 360, [[1, 1, 0.026], [2.9, 0.2, 0.008]]))],
    edge: [0.1, 0.15, (b, sr) => (strike(b, sr, { type: "lowpass", freq: 700, q: 0.7, decay: 0.008, seed: 11 }), modes(b, sr, 130, [[1, 1, 0.03], [2.3, 0.3, 0.012]]))],
  },
  wood: {
    move: [0.06, 0.11, (b, sr) => (strike(b, sr, { freq: 4200, q: 1.5, decay: 0.0015, amp: 0.5, seed: 13 }), modes(b, sr, 1900, WOOD))],
    select: [0.45, 0.16, (b, sr) => (strike(b, sr, { freq: 3000, q: 1, decay: 0.0015, amp: 0.25, seed: 17 }), modes(b, sr, 784, marimba(0.09)), modes(b, sr, 1175, marimba(0.11), { at: 0.06, amp: 0.8 }))],
    back: [0.35, 0.14, (b, sr) => (strike(b, sr, { freq: 2500, q: 1, decay: 0.0015, amp: 0.25, seed: 19 }), modes(b, sr, 523, marimba(0.08)))],
    edge: [0.1, 0.15, (b, sr) => (strike(b, sr, { type: "lowpass", freq: 900, q: 0.7, decay: 0.004, amp: 0.6, seed: 23 }), modes(b, sr, 190, WOOD.map(([r, a, d]): Mode => [r, a, d * 1.8])))],
  },
  glass: {
    move: [0.12, 0.07, (b, sr) => modes(b, sr, 2640, glass(0.025), { attack: 0.002 })],
    select: [0.9, 0.12, (b, sr) => (modes(b, sr, 1319, glass(0.22), { attack: 0.003 }), modes(b, sr, 1976, glass(0.26), { at: 0.07, amp: 0.7, attack: 0.003 }))],
    back: [0.7, 0.1, (b, sr) => modes(b, sr, 988, glass(0.18), { attack: 0.003 })],
    edge: [0.2, 0.12, (b, sr) => modes(b, sr, 330, glass(0.04), { attack: 0.002 })],
  },
  pluck: {
    move: [0.07, 0.1, (b, sr) => pluck(b, sr, 1568, { decay: 0.018, tone: 0.35, seed: 29 })],
    select: [0.45, 0.16, (b, sr) => (pluck(b, sr, 659, { decay: 0.12, tone: 0.4, seed: 31 }), pluck(b, sr, 988, { at: 0.06, decay: 0.14, tone: 0.4, amp: 0.8, seed: 37 }))],
    back: [0.35, 0.14, (b, sr) => pluck(b, sr, 494, { decay: 0.1, tone: 0.35, seed: 41 })],
    edge: [0.12, 0.15, (b, sr) => pluck(b, sr, 147, { decay: 0.035, tone: 0.25, seed: 43 })],
  },
  classic: {
    move: [0.05, 0.12, (b, sr) => glide(b, sr, 2200, 1800, 0.035)],
    select: [0.16, 0.18, (b, sr) => (glide(b, sr, 660, 660, 0.06), glide(b, sr, 990, 990, 0.09, { at: 0.05, amp: 0.9 }))],
    back: [0.11, 0.16, (b, sr) => glide(b, sr, 720, 430, 0.09)],
    edge: [0.08, 0.2, (b, sr) => glide(b, sr, 190, 150, 0.06)],
  },
};

export function renderVoice(pack: SoundPack, sound: Sound, sr: number): Float32Array<ArrayBuffer> | null {
  const voice = (PACKS[pack] ?? PACKS.soft)[sound];
  if (!voice) return null;
  const [dur, peak, draw] = voice;
  const data = new Float32Array(Math.ceil(dur * sr));
  draw(data, sr);
  let max = 0;
  for (const v of data) max = Math.max(max, Math.abs(v));
  const scale = max > 0 ? peak / max : 0, fade = Math.floor(0.008 * sr);
  for (let i = 0; i < data.length; i++) data[i] *= scale * (data.length - i < fade ? (data.length - i) / fade : 1);
  return data;
}

const rendered = new Map<string, AudioBuffer | null>();
function bufferFor(ac: AudioContext, pack: SoundPack, sound: Sound) {
  const key = `${pack}:${sound}`;
  if (rendered.has(key)) return rendered.get(key)!;
  const data = renderVoice(pack, sound, ac.sampleRate);
  let buf: AudioBuffer | null = null;
  if (data) (buf = ac.createBuffer(1, data.length, ac.sampleRate)).copyToChannel(data, 0);
  rendered.set(key, buf);
  return buf;
}

const playerUp = () => !!document.querySelector('.player-layer:not([data-leaving="true"])');
let lastMove = 0;

export function playSound(sound: Sound, { force = false } = {}) {
  const { uiSounds, uiSoundVolume, uiSoundPack } = getPrefs();
  if ((!force && (!uiSounds || !isTvMode() || playerUp())) || uiSoundVolume <= 0) return;
  if (sound === "move") {
    const now = performance.now();
    if (now - lastMove < 45) return;
    lastMove = now;
  }
  const { ctx: ac, out: gain } = audio();
  const buf = bufferFor(ac, uiSoundPack, sound);
  if (!buf) return;
  const held = sound === "move" && typeof document !== "undefined" && document.documentElement.hasAttribute("data-nav-held");
  const start = () => {
    gain.gain.value = uiSoundVolume * 0.6;
    const src = ac.createBufferSource();
    src.buffer = buf;
    if (held) {
      const cents = (Math.random() * 2 - 1) * 12;
      if (src.detune) src.detune.value = cents;
      else src.playbackRate.value = 2 ** (cents / 1200);
      const soften = ac.createGain();
      soften.gain.value = 0.65;
      src.connect(soften);
      soften.connect(gain);
    } else src.connect(gain);
    src.start();
  };
  if (ac.state === "running") return start();
  if (sound === "startup") {
    const asked = performance.now();
    void ac.resume().then(() => performance.now() - asked < 1000 && start());
  } else start();
}
