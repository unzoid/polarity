import type { ContentType } from "../types";

// Packed playlist refs: [version=1] then per title [tag] [varint IMDb num | varint len + UTF-8 id].
export interface PlaylistRef { id: string; type: ContentType; }

const [VERSION, SERIES, IMDB] = [1, 1, 2];
const IMDB_ID = /^tt(\d{1,15})$/;

function pushVarint(out: number[], n: number) {
  while (n >= 0x80) {
    out.push((n % 0x80) | 0x80);
    n = Math.floor(n / 0x80);
  }
  out.push(n);
}

export function encodeItems(items: PlaylistRef[]): Uint8Array {
  const out: number[] = [VERSION];
  const text = new TextEncoder();
  for (const item of items) {
    const series = item.type === "series" ? SERIES : 0;
    const imdb = IMDB_ID.exec(item.id);
    if (imdb && `tt${Number(imdb[1]).toString().padStart(7, "0")}` === item.id) {
      out.push(series | IMDB);
      pushVarint(out, Number(imdb[1]));
    } else {
      const bytes = text.encode(item.id);
      out.push(series);
      pushVarint(out, bytes.length);
      out.push(...bytes);
    }
  }
  return Uint8Array.from(out);
}

export function decodeItems(bytes: Uint8Array): PlaylistRef[] | null {
  if (bytes[0] !== VERSION) return null;
  const items: PlaylistRef[] = [];
  const text = new TextDecoder();
  let i = 1;
  const varint = () => {
    let [n, scale] = [0, 1];
    while (i < bytes.length) {
      const b = bytes[i++];
      n += (b & 0x7f) * scale;
      if (b < 0x80) return n;
      scale *= 0x80;
    }
    throw new Error("truncated playlist");
  };
  try {
    while (i < bytes.length) {
      const tag = bytes[i++];
      const type: ContentType = tag & SERIES ? "series" : "movie";
      if (tag & IMDB) items.push({ id: `tt${varint().toString().padStart(7, "0")}`, type });
      else {
        const len = varint();
        if (i + len > bytes.length) throw new Error("truncated playlist");
        items.push({ id: text.decode(bytes.subarray(i, i + len)), type });
        i += len;
      }
    }
  } catch {
    return null;
  }
  return items;
}

export const toHex = (bytes: Uint8Array) => "\\x" + Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");

export function fromHex(hex: string): Uint8Array {
  const h = hex.startsWith("\\x") ? hex.slice(2) : hex;
  const out = new Uint8Array(h.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(h.slice(i * 2, i * 2 + 2), 16);
  return out;
}
