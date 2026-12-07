import "./storageStub";
import { afterEach, describe, expect, test } from "bun:test";
import { batchFor, cancelBatch, runBatch, type BatchDeps } from "../src/lib/library/batchDownloads";
import type { DownloadState } from "../src/lib/library/downloads";
import {
  applyRemotePlaylists, createPlaylist, deletePlaylists, forgetPlaylists,
  playlistChanges, renamePlaylist, setPlaylistSpace, unpushedPlaylists,
} from "../src/lib/library/playlists";
import { MAX_WATCHED_BITS_BYTES, parseStremioExport, planImport, watchedCount } from "../src/lib/library/stremioImport";
import { MAX_ENTRY_BYTES, ZipError, zipText } from "../src/lib/library/zipText";
import { MAX_PICKED_BYTES, readLetterboxdFiles } from "../src/lib/library/letterboxdImport";
import type { Meta, MetaPreview, RankedStream, Video } from "../src/lib/types";

const SHOW: MetaPreview = { id: "tt0000013", type: "series", name: "Sea Watch" };
const ep = (e: number): Video => ({ id: `tt0000013:1:${e}`, title: `Ep ${e}`, season: 1, episode: e });
const src = (url: string) => ({ stream: { url } }) as RankedStream;

function makeZip(entries: { name: string; method: number; body: Uint8Array; declaredSize?: number; declaredPacked?: number; shareOffset?: number }[]): Uint8Array<ArrayBuffer> {
  const enc = new TextEncoder();
  const localParts: Uint8Array[] = [];
  const offsets: number[] = [];
  let cursor = 0;
  for (const e of entries) {
    if (e.shareOffset !== undefined) {
      offsets.push(offsets[e.shareOffset]!);
      continue;
    }
    offsets.push(cursor);
    const nameBytes = enc.encode(e.name);
    const header = new Uint8Array(30 + nameBytes.length);
    const v = new DataView(header.buffer);
    v.setUint32(0, 0x04034b50, true);
    v.setUint16(4, 20, true);
    v.setUint16(8, e.method, true);
    v.setUint32(18, e.declaredPacked ?? e.body.length, true);
    v.setUint32(22, e.declaredSize ?? e.body.length, true);
    v.setUint16(26, nameBytes.length, true);
    header.set(nameBytes, 30);
    localParts.push(header, e.body);
    cursor += header.length + e.body.length;
  }
  const cdStart = cursor;
  const cdParts: Uint8Array[] = [];
  for (let i = 0; i < entries.length; i++) {
    const e = entries[i]!;
    const nameBytes = enc.encode(e.name);
    const cd = new Uint8Array(46 + nameBytes.length);
    const v = new DataView(cd.buffer);
    v.setUint32(0, 0x02014b50, true);
    v.setUint16(4, 20, true);
    v.setUint16(6, 20, true);
    v.setUint16(10, e.method, true);
    v.setUint32(20, e.declaredPacked ?? e.body.length, true);
    v.setUint32(24, e.declaredSize ?? e.body.length, true);
    v.setUint16(28, nameBytes.length, true);
    v.setUint32(42, offsets[i]!, true);
    cd.set(nameBytes, 46);
    cdParts.push(cd);
    cursor += cd.length;
  }
  const cdSize = cursor - cdStart;
  const eocd = new Uint8Array(22);
  const ev = new DataView(eocd.buffer);
  ev.setUint32(0, 0x06054b50, true);
  ev.setUint16(8, entries.length, true);
  ev.setUint16(10, entries.length, true);
  ev.setUint32(12, cdSize, true);
  ev.setUint32(16, cdStart, true);

  const out = new Uint8Array(new ArrayBuffer(cursor + 22));
  let at = 0;
  for (const part of [...localParts, ...cdParts, eocd]) {
    out.set(part, at);
    at += part.length;
  }
  return out;
}

async function compress(bytes: Uint8Array<ArrayBuffer>, format: "deflate" | "deflate-raw"): Promise<Uint8Array<ArrayBuffer>> {
  const buf = await new Response(new Blob([bytes]).stream().pipeThrough(new CompressionStream(format))).arrayBuffer();
  return new Uint8Array(buf);
}

describe("LIB-13: Batch downloads cancel + immediate restart isolation", () => {
  test("restarting a batch while the cancelled run awaits remove/sources does not corrupt run 2 to finished or run concurrently", async () => {
    const key = "bughunt-lib13-batch";
    let releaseRun1Sources!: () => void;
    const run1SourcesGate = new Promise<void>((r) => (releaseRun1Sources = r));
    let releaseRun2Sleep!: () => void;
    const run2SleepGate = new Promise<void>((r) => (releaseRun2Sleep = r));
    const startedByRun: string[] = [];

    const state = new Map<string, DownloadState>();
    const run1Deps: BatchDeps = {
      sources: async () => {
        await run1SourcesGate;
        return [src("https://media.example.com/run1.mkv")];
      },
      start: async (_, v) => {
        startedByRun.push(`run1:${v.id}`);
        state.set(v.id, "done");
        return null;
      },
      status: async (id) => (state.has(id) ? { state: state.get(id)!, fraction: 0.5 } : undefined),
      pause: async () => {},
      resume: async () => {},
      remove: async (id) => void state.delete(id),
      sleep: async () => {},
    };

    let run2Polls = 0;
    let run2SleepCalls = 0;
    const run2Deps: BatchDeps = {
      sources: async () => [src("https://media.example.com/run2.mkv")],
      start: async (_, v) => {
        startedByRun.push(`run2:${v.id}`);
        state.set(v.id, "downloading");
        return null;
      },
      status: async (id) => {
        if (state.get(id) === "downloading" && ++run2Polls >= 2) state.set(id, "done");
        return state.has(id) ? { state: state.get(id)!, fraction: 0.5 } : undefined;
      },
      pause: async () => {},
      resume: async () => {},
      remove: async (id) => void state.delete(id),
      sleep: async () => {
        if (++run2SleepCalls === 1) await run2SleepGate;
      },
    };

    const p1 = runBatch(key, SHOW, [ep(1)], run1Deps);
    await Bun.sleep(5);
    cancelBatch(key);

    // Immediately start Run 2 on ep(2) while Run 1 is still awaiting run1SourcesGate!
    const p2 = runBatch(key, SHOW, [ep(2)], run2Deps);
    await Bun.sleep(10);
    expect(batchFor(key)?.state).toBe("running");

    // Now Run 1's awaited sources() resolves -> Run 1 must exit cleanly without starting ep(1) or flipping Run 2 to "finished"!
    releaseRun1Sources();
    const res1 = await p1;
    expect(res1.state).toBe("cancelled");
    expect(batchFor(key)?.state).toBe("running");
    expect(startedByRun).toEqual(["run2:tt0000013:1:2"]);

    // Now let Run 2 complete normally.
    releaseRun2Sleep();
    const res2 = await p2;
    expect(res2).toMatchObject({ state: "finished", done: 1, failed: 0 });
  });

  test("restarting a batch while the cancelled run awaits deps.remove does not flip run 2 to finished", async () => {
    const key = "bughunt-lib13-remove";
    let releaseRemove!: () => void;
    const removeGate = new Promise<void>((r) => (releaseRemove = r));
    let releaseRun2!: () => void;
    const run2Gate = new Promise<void>((r) => (releaseRun2 = r));
    const state = new Map<string, DownloadState>();
    let polls2 = 0;

    const p1 = runBatch(key, SHOW, [ep(1)], {
      sources: async () => [src("https://media.example.com/1.mkv")],
      start: async (_, v) => { state.set(v.id, "downloading"); return null; },
      status: async (id) => (state.has(id) ? { state: state.get(id)!, fraction: 0.2 } : undefined),
      pause: async () => {},
      resume: async () => {},
      remove: async (id) => { await removeGate; state.delete(id); },
      sleep: async () => { cancelBatch(key); },
    });
    await Bun.sleep(10);

    const p2 = runBatch(key, SHOW, [ep(2)], {
      sources: async () => [src("https://media.example.com/2.mkv")],
      start: async (_, v) => { state.set(v.id, "downloading"); return null; },
      status: async (id) => {
        if (state.get(id) === "downloading" && ++polls2 >= 2) state.set(id, "done");
        return state.has(id) ? { state: state.get(id)!, fraction: 0.5 } : undefined;
      },
      pause: async () => {},
      resume: async () => {},
      remove: async (id) => void state.delete(id),
      sleep: async () => { await run2Gate; },
    });
    await Bun.sleep(10);
    expect(batchFor(key)?.state).toBe("running");

    // Run 1 finishes deps.remove AFTER Run 2 has started -> must NOT mark Run 2 "finished".
    releaseRemove();
    await p1;
    expect(batchFor(key)?.state).toBe("running");

    releaseRun2();
    const res2 = await p2;
    expect(res2).toMatchObject({ state: "finished", done: 1 });
  });
});

describe("LIB-14 & LIB-15: Stremio import timestamps and deflate bomb protection", () => {
  test("LIB-14: fractional timestamps are floored and missing-timestamp series watched bits clamp updatedAt >= 0", async () => {
    const bits = new Uint8Array([0b00000111]);
    const deflated = await compress(bits, "deflate");
    const b64 = btoa(String.fromCharCode(...deflated));
    const raw = JSON.stringify([
      {
        _id: "tt0000014",
        type: "series",
        name: "Tidewater",
        _ctime: 1700000000123.75,
        state: {
          watched: `tt0000014:1:3:3:${b64}`,
          lastWatched: 0,
        },
      },
    ]);
    const exp = parseStremioExport(raw);
    expect(exp.items).toHaveLength(1);
    expect(Number.isInteger(exp.items[0]!.addedAt)).toBe(true);
    expect(exp.items[0]!.addedAt).toBe(1700000000123);

    const meta = {
      id: "tt0000014",
      type: "series",
      name: "Tidewater",
      videos: [
        { id: "tt0000014:1:1", title: "Ep 1", season: 1, episode: 1 },
        { id: "tt0000014:1:2", title: "Ep 2", season: 1, episode: 2 },
        { id: "tt0000014:1:3", title: "Ep 3", season: 1, episode: 3 },
      ],
    } as Meta;
    const plan = await planImport(exp, new Map([["tt0000014", meta]]), { library: true, watched: true, resume: false, addons: false });
    expect(plan.progress).toHaveLength(3);
    for (const p of plan.progress) {
      expect(Number.isInteger(p.updatedAt)).toBe(true);
      expect(p.updatedAt).toBeGreaterThanOrEqual(0);
    }
  });

  test("LIB-15: readWatchedBits/watchedCount rejects deflate streams inflating beyond MAX_WATCHED_BITS_BYTES", async () => {
    const bomb = new Uint8Array(new ArrayBuffer(MAX_WATCHED_BITS_BYTES + 4096));
    bomb.fill(0xff);
    const deflated = await compress(bomb, "deflate");
    const b64 = btoa(String.fromCharCode(...deflated));
    const field = `tt0000015:1:1:100:${b64}`;
    expect(await watchedCount(field)).toBe(0);
  });
});

describe("LIB-16: ZIP aggregate byte cap and stored-entry validation", () => {
  test("multi-entry overlapping-offset ZIP exceeding aggregate budget is rejected with ZipError", async () => {
    const payload = new Uint8Array(new ArrayBuffer(4096)).fill(65); // 4 KB of 'A'
    const deflated = await compress(payload, "deflate-raw");
    const zip = makeZip([
      { name: "a/watched.csv", method: 8, body: deflated, declaredSize: payload.length },
      { name: "b/watched.csv", method: 8, body: deflated, declaredSize: payload.length, shareOffset: 0 },
      { name: "c/watched.csv", method: 8, body: deflated, declaredSize: payload.length, shareOffset: 0 },
    ]);
    // 3 * 4096 = 12288 > 8192 custom aggregate budget
    await expect(zipText(zip, (p) => p.endsWith(".csv"), { maxTotalBytes: 8192 })).rejects.toBeInstanceOf(ZipError);
    // 12288 <= 16384 succeeds
    const ok = await zipText(zip, (p) => p.endsWith(".csv"), { maxTotalBytes: 16384 });
    expect(ok.size).toBe(3);
  });

  test("stored entry (method 0) with packed !== size or packed > MAX_ENTRY_BYTES is rejected", async () => {
    const payload = new Uint8Array(new ArrayBuffer(32)).fill(66);
    const mismatchZip = makeZip([{ name: "watched.csv", method: 0, body: payload, declaredSize: 0, declaredPacked: 32 }]);
    await expect(zipText(mismatchZip, () => true)).rejects.toBeInstanceOf(ZipError);

    const hugeStoredZip = makeZip([{ name: "watched.csv", method: 0, body: payload, declaredSize: 10, declaredPacked: MAX_ENTRY_BYTES + 1 }]);
    await expect(zipText(hugeStoredZip, () => true)).rejects.toBeInstanceOf(ZipError);
  });

  test("readLetterboxdFiles enforces MAX_PICKED_BYTES on returned buffer length even if File.size is spoofed", async () => {
    const spoofed = {
      name: "watched.csv",
      size: 10,
      bytes: async () => new Uint8Array(MAX_PICKED_BYTES + 1),
    } as unknown as File;
    await expect(readLetterboxdFiles([spoofed])).rejects.toThrow("too large");
  });
});

describe("LIB-21: Playlists monotonic updatedAt, control char stripping, and dirty pruning", () => {
  const SPACE = "bughunt-lib21-space";
  afterEach(() => {
    forgetPlaylists(SPACE);
    setPlaylistSpace(null);
  });

  test("control chars are stripped, clock-skewed edits/deletes advance updatedAt monotonically, and remote overwrites clear dirty", () => {
    setPlaylistSpace(SPACE);
    const created = createPlaylist("Road\tTrips\n\u0007\u007fBest");
    expect(created).not.toBeNull();
    expect(created!.name).toBe("Road Trips Best");

    // Simulate a remote update from a clock 60 seconds in the future.
    const futureTs = Date.now() + 60_000;
    applyRemotePlaylists(SPACE, [{ id: created!.id, name: "Remote Future", items: new Uint8Array(), deleted: false, updatedAt: futureTs }], "c1");
    // Remote overwrite must prune created.id from dirty!
    expect(unpushedPlaylists(SPACE)).toBe(0);

    // Local rename under clock skew MUST produce updatedAt > futureTs and strip control chars.
    renamePlaylist(created!.id, "Local\r\nRenamed\u0000");
    const afterRename = playlistChanges(SPACE).rows.find((r) => r.id === created!.id)!;
    expect(afterRename.name).toBe("Local Renamed");
    expect(afterRename.updatedAt).toBeGreaterThan(futureTs);

    // Local delete under clock skew MUST also advance updatedAt monotonically.
    const afterRenameTs = afterRename.updatedAt;
    deletePlaylists([created!.id]);
    const afterDelete = playlistChanges(SPACE).rows.find((r) => r.id === created!.id)!;
    expect(afterDelete.deleted).toBe(true);
    expect(afterDelete.updatedAt).toBeGreaterThan(afterRenameTs);

    // Applying an even newer remote update clears dirty again.
    applyRemotePlaylists(SPACE, [{ id: created!.id, name: "Gone", items: new Uint8Array(), deleted: true, updatedAt: afterDelete.updatedAt + 10 }], "c2");
    expect(unpushedPlaylists(SPACE)).toBe(0);
  });
});
