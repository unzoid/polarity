import { useEffect, useState } from "react";
import { isDesktop, isIpad, isTvDevice, os } from "../platform/device";
import type { Device, DeviceForm } from "./bestMatch";

type Caps = Pick<Device, "hdr" | "dolbyVision" | "hevc" | "av1" | "hevc4k" | "av14k">;
type System = Omit<Caps, "hdr">;
type Engine = "mpv" | "html";
interface ProbeSpec { contentType: string; width: number; height: number; bitrate: number }

const spec = (codec: string, width = 1920, height = 1080, bitrate = 8_000_000): ProbeSpec => ({
  contentType: `video/mp4; codecs="${codec}"`, width, height, bitrate,
});

async function decodes(video: ProbeSpec): Promise<{ supported: boolean; hardware: boolean } | null> {
  const mc = (navigator as { mediaCapabilities?: MediaCapabilities }).mediaCapabilities;
  if (!mc?.decodingInfo) return null;
  try {
    const info = await mc.decodingInfo({ type: "file", video: { ...video, framerate: 24 } });
    return { supported: info.supported, hardware: info.supported && info.powerEfficient };
  } catch { return null; }
}

async function decodesPreferred(primary: ProbeSpec, fallback?: ProbeSpec) {
  const first = await decodes(primary);
  return first && (first.supported || !fallback) ? first : fallback ? decodes(fallback) : first;
}

const hdrScreen = (): boolean | null => (typeof matchMedia === "function" ? matchMedia("(dynamic-range: high)").matches : null);

export function detectDeviceForm(): DeviceForm {
  if (isTvDevice) return "tv";
  if (isDesktop) return "desktop";
  if (isIpad) return "tablet";
  if (os === "android" || os === "ios") {
    return typeof window !== "undefined" && Math.min(window.screen.width, window.screen.height) >= 700 ? "tablet" : "phone";
  }
  return "desktop";
}

let probed: Promise<System> | undefined;
let resolvedSystem: System | undefined;
const probe = () =>
  (probed ??= Promise.all([
    decodesPreferred(spec("hvc1.2.4.L120.B0"), spec("hvc1.1.6.L120.90")),
    decodesPreferred(spec("av01.0.08M.10"), spec("av01.0.08M.08")),
    decodesPreferred(spec("hvc1.2.4.L150.B0", 3840, 2160, 20_000_000)),
    decodesPreferred(spec("av01.0.12M.10", 3840, 2160, 15_000_000)),
    decodes(spec("dvh1.05.06")),
  ]).then(([hevc, av1, hevc4k, av14k, dv]) => {
    resolvedSystem = {
      hevc: hevc?.hardware ?? null, av1: av1?.hardware ?? null,
      hevc4k: hevc4k?.hardware ?? null, av14k: av14k?.hardware ?? null,
      dolbyVision: dv?.supported ?? null,
    };
    return resolvedSystem;
  }));

if (typeof navigator !== "undefined") void probe();

export function deviceCaps(engine: Engine | null, hwdec: boolean, system: System, hdr: boolean | null): Caps {
  const hw = (v: boolean | null) => (engine === "mpv" && !hwdec ? false : v);
  return {
    hdr,
    dolbyVision: engine === "mpv" ? true : engine === "html" ? system.dolbyVision : null,
    hevc: hw(system.hevc),
    av1: hw(system.av1),
    ...(system.hevc4k !== undefined ? { hevc4k: hw(system.hevc4k) } : {}),
    ...(system.av14k !== undefined ? { av14k: hw(system.av14k) } : {}),
  };
}

const UNKNOWN: System = { hevc: null, av1: null, hevc4k: null, av14k: null, dolbyVision: null };

export function useDeviceCaps(engine: Engine | null, hwdec: boolean): Caps {
  const [system, setSystem] = useState<System>(() => resolvedSystem ?? UNKNOWN);
  const [hdr, setHdr] = useState<boolean | null>(hdrScreen);
  useEffect(() => {
    if (resolvedSystem) {
      setSystem((prev) => (prev === resolvedSystem ? prev : resolvedSystem!));
      return;
    }
    let live = true;
    void probe().then((s) => live && setSystem(s));
    return () => void (live = false);
  }, []);
  useEffect(() => {
    if (typeof matchMedia !== "function") return;
    const mq = matchMedia("(dynamic-range: high)");
    setHdr((prev) => (prev === mq.matches ? prev : mq.matches));
    const onChange = (e: MediaQueryListEvent) => setHdr(e.matches);
    mq.addEventListener?.("change", onChange);
    return () => mq.removeEventListener?.("change", onChange);
  }, []);
  return deviceCaps(engine, hwdec, system, hdr);
}
