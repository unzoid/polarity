import { useEffect, useRef } from "react";
import { call } from "../../lib/platform";
import { cropsBars, usePrefs } from "../../lib/settings";
import { warnFailed } from "../../lib/errors";
import type { MpvMedia } from "./mpvMedia";

export function useMpvTune(mpv: MpvMedia | null, fullscreen = false) {
  const p = usePrefs();
  const autocrop = cropsBars(p.cropMode);
  const tune = {
    dialogueBoost: p.dialogueBoost, volumeLeveling: p.volumeLeveling, drcProfile: p.drcProfile,
    hwdec: p.hwdec, deband: p.deband, frameRateMatch: p.frameRateMatch, fullscreen, autocrop,
    lookahead: p.autocropLookahead, everyFrame: p.autocropEveryFrame,
    buffer: p.buffer, passthrough: p.passthrough, hdr: p.hdrOutput, subHdr: p.subtitleHdrPeak,
  };
  const key = JSON.stringify(tune);
  const lastSent = useRef<{ mpv: MpvMedia; key: string; audioChannels: number } | null>(null);

  useEffect(() => {
    if (!mpv) return;
    const apply = () => {
      const audioChannels = Math.max(0, Math.min(255, Math.round(mpv.playing("audio")?.["demux-channel-count"] ?? 0)));
      const prev = lastSent.current;
      if (prev && prev.mpv === mpv && prev.key === key && prev.audioChannels === audioChannels) return;
      lastSent.current = { mpv, key, audioChannels };
      void call("mpv_tune", { tune: { ...tune, audioChannels } }).catch(warnFailed("mpv_tune"));
    };
    apply();
    mpv.addEventListener("loadedmetadata", apply);
    mpv.addEventListener("tracks", apply);
    return () => { mpv.removeEventListener("loadedmetadata", apply); mpv.removeEventListener("tracks", apply); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mpv, key]);
}
