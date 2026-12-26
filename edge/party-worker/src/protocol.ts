/**
 * Binary wire codecs for Polarity's Zero-Heartbeat Edge Watch Party.
 * Exact byte-for-byte match with `crates/party/src/anchor.rs`.
 */

export const ANCHOR_WIRE_LEN = 48;
export const ANCHOR_VERSION = 1;
export const NTP_WIRE_LEN = 25; // [u8 kind=0x02, f64 t1, f64 t2, f64 t3]
export const MSG_KIND_NTP = 0x02;
export const MIN_PLAYBACK_RATE = 0.25;
export const MAX_PLAYBACK_RATE = 4.0;
export const MAX_ANCHOR_POS_S = 86_400 * 7; // 7 days ceiling
export const U64_MAX = 0xffff_ffff_ffff_ffffn;

const FLAG_PLAYING = 1 << 0;
const FLAG_BUFFERING_HOLD = 1 << 1;

export const ROOM_CODE_RE = /^[A-Z0-9]{6}$/;

export interface TimelineAnchor {
  playing: boolean;
  bufferingHold: boolean;
  rate: number;
  anchorPosS: number;
  anchorWallMs: number;
  epoch: bigint;
  mediaHash: bigint;
  seq: bigint;
}

export function encodeTimelineAnchor(a: TimelineAnchor): Uint8Array {
  const buf = new ArrayBuffer(ANCHOR_WIRE_LEN);
  const view = new DataView(buf);
  let header = (ANCHOR_VERSION << 24) >>> 0;
  if (a.playing) header |= FLAG_PLAYING;
  if (a.bufferingHold) header |= FLAG_BUFFERING_HOLD;
  view.setUint32(0, header, true);
  view.setFloat32(4, a.rate, true);
  view.setFloat64(8, a.anchorPosS, true);
  view.setFloat64(16, a.anchorWallMs, true);
  view.setBigUint64(24, a.epoch, true);
  view.setBigUint64(32, a.mediaHash, true);
  view.setBigUint64(40, a.seq, true);
  return new Uint8Array(buf);
}

export function decodeTimelineAnchor(bytes: Uint8Array): TimelineAnchor | null {
  if (bytes.byteLength !== ANCHOR_WIRE_LEN) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const header = view.getUint32(0, true);
  if ((header >>> 24) !== ANCHOR_VERSION) return null;
  const rate = view.getFloat32(4, true);
  const anchorPosS = view.getFloat64(8, true);
  const anchorWallMs = view.getFloat64(16, true);
  if (
    !Number.isFinite(rate) ||
    rate < MIN_PLAYBACK_RATE ||
    rate > MAX_PLAYBACK_RATE ||
    !Number.isFinite(anchorPosS) ||
    anchorPosS < 0 ||
    anchorPosS > MAX_ANCHOR_POS_S ||
    !Number.isFinite(anchorWallMs)
  ) {
    return null;
  }
  return {
    playing: (header & FLAG_PLAYING) !== 0,
    bufferingHold: (header & FLAG_BUFFERING_HOLD) !== 0,
    rate,
    anchorPosS,
    anchorWallMs,
    epoch: view.getBigUint64(24, true),
    mediaHash: view.getBigUint64(32, true),
    seq: view.getBigUint64(40, true),
  };
}

export function isSupersededBy(cur: TimelineAnchor | null, cand: TimelineAnchor): boolean {
  if (!cur) return true;
  return cand.epoch > cur.epoch || (cand.epoch === cur.epoch && cand.seq > cur.seq);
}

/**
 * Computes the next server-authoritative `(epoch, seq)` revision after LWW validation.
 * Rejects stale/duplicate candidates and clamps arbitrarily large jumps (including `u64::MAX`)
 * to single-step increments matching `EdgePartyClient` (`(1, 1)` initial, `(epoch+1, 0)` on epoch
 * bump, `(epoch, seq+1)` within the same epoch).
 */
export function nextAuthoritativeRevision(
  cur: TimelineAnchor | null,
  cand: TimelineAnchor,
): { epoch: bigint; seq: bigint } | null {
  if (!isSupersededBy(cur, cand)) return null;
  if (!cur) return { epoch: 1n, seq: 1n };
  if (cand.epoch > cur.epoch) {
    if (cur.epoch >= U64_MAX) return null;
    return { epoch: cur.epoch + 1n, seq: 0n };
  }
  if (cur.seq < U64_MAX) {
    return { epoch: cur.epoch, seq: cur.seq + 1n };
  }
  if (cur.epoch < U64_MAX) {
    return { epoch: cur.epoch + 1n, seq: 0n };
  }
  return null;
}

export function encodeNtpPacket(t1: number, t2: number, t3: number): Uint8Array {
  const buf = new ArrayBuffer(NTP_WIRE_LEN);
  const view = new DataView(buf);
  view.setUint8(0, MSG_KIND_NTP);
  view.setFloat64(1, t1, true);
  view.setFloat64(9, t2, true);
  view.setFloat64(17, t3, true);
  return new Uint8Array(buf);
}

export function decodeNtpPacket(bytes: Uint8Array): { t1: number; t2: number; t3: number } | null {
  if (bytes.byteLength !== NTP_WIRE_LEN) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (view.getUint8(0) !== MSG_KIND_NTP) return null;
  const [t1, t2, t3] = [view.getFloat64(1, true), view.getFloat64(9, true), view.getFloat64(17, true)];
  if (!Number.isFinite(t1) || !Number.isFinite(t2) || !Number.isFinite(t3)) return null;
  return { t1, t2, t3 };
}

export function mediaIdHash(videoId: string): bigint {
  let h = 0xcbf29ce484222325n;
  const enc = new TextEncoder().encode(videoId);
  for (const b of enc) {
    h ^= BigInt(b);
    h = (h * 0x0100000001b3n) & 0xffffffffffffffffn;
  }
  return h;
}

/** Project an NTP-synchronized sample to the server's clock without losing time in transit. */
export function stampAnchor(
  cur: TimelineAnchor | null, cand: TimelineAnchor, revision: Pick<TimelineAnchor, "epoch" | "seq">, now: number,
): TimelineAnchor {
  const anchorWallMs = Math.max(now, cur?.anchorWallMs ?? now);
  const elapsed = anchorWallMs - cand.anchorWallMs;
  // Zero and grossly skewed clocks carry no usable transit-time information.
  const advance = cand.playing && !cand.bufferingHold && cand.anchorWallMs > 0 && Math.abs(elapsed) <= 5000
    ? Math.max(0, Math.min(2500, elapsed)) * cand.rate / 1000 : 0;
  const anchorPosS = Math.min(MAX_ANCHOR_POS_S, Math.max(0, cand.anchorPosS + advance));
  return { ...cand, ...revision, anchorWallMs, anchorPosS };
}
