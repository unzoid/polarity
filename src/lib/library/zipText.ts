// Stored and deflated ZIP text extraction via DecompressionStream (no ZIP64/encryption; bounded sizes).
export const MAX_ENTRY_BYTES = 32 * 1024 * 1024;
export const MAX_TOTAL_BYTES = 64 * 1024 * 1024;
export const MAX_ENTRIES = 10_000;

export class ZipError extends Error {}

async function inflateRaw(bytes: Uint8Array<ArrayBuffer>, limit: number): Promise<Uint8Array> {
  const reader = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("deflate-raw")).getReader();
  const parts: Uint8Array[] = [];
  let size = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.length;
      if (size > limit) {
        await reader.cancel().catch(() => {});
        throw new ZipError("A file in this ZIP is larger than it says.");
      }
      parts.push(value);
    }
  } finally {
    reader.releaseLock();
  }
  const out = new Uint8Array(size);
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

export async function zipText(
  data: Uint8Array<ArrayBuffer>,
  wanted: (path: string) => boolean,
  opts?: { maxTotalBytes?: number },
): Promise<Map<string, string>> {
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  const u16 = (o: number) => view.getUint16(o, true);
  const u32 = (o: number) => view.getUint32(o, true);
  if (view.byteLength < 22) throw new ZipError("This file isn't a ZIP archive.");
  let end = view.byteLength - 22;
  const minEnd = Math.max(0, end - 0xffff);
  while (end >= minEnd && u32(end) !== 0x06054b50) end--;
  if (end < minEnd) throw new ZipError("This file isn't a ZIP archive.");
  const count = u16(end + 10);
  let at = u32(end + 16);
  if (count === 0xffff || at === 0xffffffff) throw new ZipError("This ZIP is too large to read here.");
  if (count > MAX_ENTRIES) throw new ZipError("This ZIP holds too many files.");

  const decoder = new TextDecoder("utf-8");
  const out = new Map<string, string>();
  const maxTotal = opts?.maxTotalBytes ?? MAX_TOTAL_BYTES;
  let totalBytes = 0;
  for (let n = 0; n < count; n++) {
    if (at + 46 > end || u32(at) !== 0x02014b50) throw new ZipError("This ZIP is damaged.");
    const [flags, method, packed, size, nameLen, local] = [u16(at + 8), u16(at + 10), u32(at + 20), u32(at + 24), u16(at + 28), u32(at + 42)];
    const path = decoder.decode(data.subarray(at + 46, at + 46 + nameLen));
    at += 46 + nameLen + u16(at + 30) + u16(at + 32);
    if (path.endsWith("/") || flags & 1 || (method !== 0 && method !== 8) || !wanted(path)) continue;
    if (size > MAX_ENTRY_BYTES) throw new ZipError(`${path} is too large to read.`);
    if (method === 0 && (packed !== size || packed > MAX_ENTRY_BYTES)) throw new ZipError("This ZIP is damaged.");
    const remaining = maxTotal - totalBytes;
    if (size > remaining) throw new ZipError("This ZIP is too large to read.");
    if (local + 30 > data.length || u32(local) !== 0x04034b50) throw new ZipError("This ZIP is damaged.");
    const start = local + 30 + u16(local + 26) + u16(local + 28);
    if (start + packed > data.length) throw new ZipError("This ZIP is damaged.");
    const body = data.subarray(start, start + packed);
    try {
      const raw = method === 0 ? body : await inflateRaw(body, Math.min(size, remaining));
      totalBytes += raw.length;
      if (totalBytes > maxTotal) throw new ZipError("This ZIP is too large to read.");
      out.set(path, decoder.decode(raw));
    } catch (e) {
      throw e instanceof ZipError ? e : new ZipError("This ZIP is damaged.");
    }
  }
  return out;
}
