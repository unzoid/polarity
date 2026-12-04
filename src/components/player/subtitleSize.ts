/** Mirrors mpv/libass and browser ::cue subtitle sizing for the settings preview. */

export interface OsdDimensions {
  w: number; h: number; mt: number; mb: number; ml: number; mr: number;
}

export interface MpvSubOptions {
  fontSize: number; scale: number; borderSize: number; shadowOffset: number;
  marginX: number; marginY: number; pos: number;
  scaleByWindow: boolean; scaleWithWindow: boolean; useMargins: boolean;
}

export const MPV_SUB_DEFAULTS: MpvSubOptions = {
  fontSize: 52, scale: 1, borderSize: 1.6, shadowOffset: 1,
  marginX: 25, marginY: 22, pos: 100,
  scaleByWindow: true, scaleWithWindow: true, useMargins: true,
};

export interface SubtitleBox {
  line: number; border: number; shadow: number; bottom: number; side: number;
}

const MPV_RES_Y = 720;
const PLAY_RES_Y = 288;
const PLAY_RES_X = 384;

const lrint = (x: number) => {
  const r = Math.round(x);
  return Math.abs(x % 1) === 0.5 && r % 2 !== 0 ? r - 1 : r;
};

export function mpvSubtitleBox(osd: OsdDimensions, o: MpvSubOptions, cssPerPx: number): SubtitleBox {
  const { w, h } = osd;
  const vidW = w - osd.ml - osd.mr;
  const vidH = h - osd.mt - osd.mb;
  const fitW = vidW * h >= vidH * w ? w : (vidW * h) / Math.max(vidH, 1);
  const fitH = vidW * h <= vidH * w ? h : (vidH * w) / Math.max(vidW, 1);

  let fontScale = o.scale;
  if (o.scaleWithWindow) {
    const libassHeight = !o.useMargins || vidW < 1 ? vidH : Math.min(h, (w / vidW) * vidH);
    fontScale *= h / Math.max(libassHeight, 1);
  }
  if (!o.scaleByWindow && h) fontScale /= h / MPV_RES_Y;

  const screenH = o.useMargins ? fitH : vidH;
  const perUnit = (screenH / PLAY_RES_Y) * fontScale;
  const toTrack = PLAY_RES_Y / MPV_RES_Y;
  const marginV = lrint(Math.trunc(o.marginY * toTrack) * fontScale);
  const playResX = (PLAY_RES_Y * vidW) / Math.max(vidH, 1);
  const marginL = lrint(Math.trunc(o.marginX * toTrack) * (playResX / PLAY_RES_X));

  const scrBottom = o.useMargins ? ((PLAY_RES_Y - marginV) * fitH) / PLAY_RES_Y + (h - fitH) : ((PLAY_RES_Y - marginV) * vidH) / PLAY_RES_Y + osd.mt;
  const scrTop = o.useMargins ? 0 : osd.mt;
  const lineBottom = scrBottom + ((scrTop - scrBottom) * (100 - o.pos)) / 100;
  const side = o.useMargins ? (marginL * fitW) / Math.max(playResX, 1) : osd.ml + (marginL * vidW) / Math.max(playResX, 1);
  const scalePx = toTrack * perUnit * cssPerPx;

  return {
    line: o.fontSize * scalePx,
    border: o.borderSize * scalePx,
    shadow: o.shadowOffset * scalePx,
    bottom: (h - lineBottom) * cssPerPx,
    side: side * cssPerPx,
  };
}

export const fontSizeForLine = (line: number, extent: number) => line / (extent > 0 ? extent : 1);
export const cueFontSize = (viewportWidth: number, remPx: number, scale: number) =>
  Math.min(Math.max(1.5 * remPx, 0.03 * viewportWidth), 4 * remPx) * scale;
export const CUE_LINE_HEIGHT = 1.25;
