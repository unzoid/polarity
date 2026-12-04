/** Binary LEB128 codec for `progress.entries` (v1: [version] + sorted [flags][key][season?][episode?][pos][dur][age]). */
export interface ProgressEntry { videoId: string; season?: number; episode?: number; position: number; duration: number; updatedAt: number; }
export type EntryToPack = Omit<ProgressEntry, "season" | "episode"> & { season?: number | null; episode?: number | null };

const [VERSION, OWN, SEASON_EPISODE, EPISODE, OTHER, HAS_SEASON, HAS_EPISODE] = [1, 0, 1, 2, 3, 4, 8];
const NUMBER = "(0|[1-9]\\d{0,14})";
const [SE, E] = [new RegExp(`^${NUMBER}:${NUMBER}$`), new RegExp(`^${NUMBER}$`)];

function pushVarint(out: number[], ...ns: number[]) {
  for (let n of ns) {
    if (!Number.isSafeInteger(n) || n < 0) throw new RangeError(`not a varint: ${n}`);
    while (n >= 0x80) { out.push((n % 0x80) | 0x80); n = Math.floor(n / 0x80); }
    out.push(n);
  }
}

const whole = (s: number) => (Number.isFinite(s) && s > 0 ? Math.round(s) : 0);

function key(metaId: string, e: EntryToPack): { key: number[]; season?: number; episode?: number } {
  const [season, episode] = [e.season ?? undefined, e.episode ?? undefined];
  if (e.videoId === metaId) return { key: [OWN], season, episode };
  const rest = e.videoId.startsWith(`${metaId}:`) ? e.videoId.slice(metaId.length + 1) : null;
  const se = rest !== null ? SE.exec(rest) : null;
  if (se && season !== undefined && episode !== undefined && Number(se[1]) === season && Number(se[2]) === episode) {
    const out = [SEASON_EPISODE]; pushVarint(out, season, episode); return { key: out };
  }
  const ep = rest !== null ? E.exec(rest) : null;
  if (ep && episode !== undefined && Number(ep[1]) === episode) {
    const out = [EPISODE]; pushVarint(out, episode); return { key: out, season };
  }
  const bytes = new TextEncoder().encode(e.videoId);
  const out = [OTHER]; pushVarint(out, bytes.length); out.push(...bytes);
  return { key: out, season, episode };
}

function compareBytes(a: number[], b: number[]) {
  for (let i = 0; i < a.length && i < b.length; i++) if (a[i] !== b[i]) return a[i] - b[i];
  return a.length - b.length;
}

export const newestAt = (entries: { updatedAt: number }[]) => entries.reduce((max, e) => Math.max(max, e.updatedAt), 0);

export function encodeEntries(metaId: string, entries: EntryToPack[]): Uint8Array {
  const newest = new Map<string, EntryToPack>();
  for (const e of entries) if ((newest.get(e.videoId)?.updatedAt ?? -Infinity) < e.updatedAt) newest.set(e.videoId, e);
  const vals = [...newest.values()];
  const top = newestAt(vals);
  const coded = vals.map((e) => {
    const k = key(metaId, e);
    const flags = (e.season != null ? HAS_SEASON : 0) | (e.episode != null ? HAS_EPISODE : 0);
    const tail: number[] = [];
    if (k.season !== undefined) pushVarint(tail, k.season);
    if (k.episode !== undefined) pushVarint(tail, k.episode);
    pushVarint(tail, whole(e.position), whole(e.duration), top - e.updatedAt);
    return { key: k.key, flags, tail };
  });
  coded.sort((a, b) => compareBytes(a.key, b.key));
  const out = [VERSION];
  for (const c of coded) out.push(c.key[0] | c.flags, ...c.key.slice(1), ...c.tail);
  return Uint8Array.from(out);
}

export function decodeEntries(metaId: string, bytes: Uint8Array, rowAt: number): ProgressEntry[] | null {
  if (bytes[0] !== VERSION) return null;
  let i = 1;
  const varint = () => {
    let [n, scale] = [0, 1];
    while (i < bytes.length) {
      const b = bytes[i++];
      n += (b & 0x7f) * scale;
      if (b < 0x80) {
        if (!Number.isSafeInteger(n)) throw new RangeError("varint too large");
        return n;
      }
      scale *= 0x80;
    }
    throw new RangeError("truncated progress entries");
  };
  const entries: ProgressEntry[] = [];
  try {
    while (i < bytes.length) {
      const flags = bytes[i++];
      if (flags > 15) return null;
      let videoId = metaId;
      let season: number | undefined;
      let episode: number | undefined;
      const kind = flags & 3;
      if (kind === SEASON_EPISODE) { [season, episode] = [varint(), varint()]; videoId = `${metaId}:${season}:${episode}`; }
      else if (kind === EPISODE) { episode = varint(); videoId = `${metaId}:${episode}`; }
      else if (kind === OTHER) {
        const len = varint();
        if (i + len > bytes.length) return null;
        videoId = new TextDecoder("utf-8", { fatal: true }).decode(bytes.subarray(i, i + len));
        i += len;
      }
      if (flags & HAS_SEASON && season === undefined) season = varint();
      if (flags & HAS_EPISODE && episode === undefined) episode = varint();
      const [position, duration, age] = [varint(), varint(), varint()];
      if (age > rowAt) return null;
      entries.push({ videoId, ...(season !== undefined && { season }), ...(episode !== undefined && { episode }), position, duration, updatedAt: rowAt - age });
    }
  } catch { return null; }
  return entries;
}
