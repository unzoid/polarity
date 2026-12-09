import { useQuery } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { aniSkipSegments } from "../../lib/anime";
import { api } from "../../lib/api";
import { t, useT } from "../../lib/i18n";
import { keys } from "../../lib/net";
import { shortcutText } from "../../lib/settings";
import type { SkipSegments, Span } from "../../lib/types";
import { useHandFocus } from "../../lib/ui";
import { Close, SkipForward } from "../icons";
import { bindMediaEvents } from "../shared/player/playerUi";
import { Tip } from "../ui/Tooltip";
import { isMpv, type MediaLike, type MpvChapter } from "./mpvMedia";
import { useMediaTime } from "./useMediaTime";

export interface ActiveSkip { kind: "intro" | "recap" | "credits"; label: string; span: Span; }

const MIN_LEFT = 2;
export const SKIP_ALONE_MS = 6000;
const OPENING_NAME = /^(opening( credits| sequence| titles?)?|op\d*|title sequence|main titles?)$/i;
const INTRO_NAME = /^intro(duction)?$/i;
const RECAP_NAME = /^(recap|previously( on)?\b.*)$/i;
const OUTRO_NAME = /^(outro|ending( credits)?|ed\d*|end credits|closing credits|credits)$/i;

export function useSkipSegments({
  videoId, started, autoSkip, autoSkipDelay, media, preferFile, seekTo, onAutoSkipped, online: lookUp = true,
}: {
  videoId: string; started: boolean; autoSkip: { intro: boolean; recap: boolean }; autoSkipDelay: number;
  media: MediaLike | null; preferFile: boolean; seekTo: (t: number) => void; onAutoSkipped: (label: string) => void; online?: boolean;
}) {
  const tr = useT();
  const { data: online } = useQuery({
    queryKey: keys.skipSegments(videoId),
    queryFn: async () => {
      const introDb = await api.skipSegments(videoId).catch(() => undefined);
      if (introDb?.intro && introDb?.outro) return introDb;
      const anime = await aniSkipSegments(videoId).catch(() => ({}));
      if (!introDb && !Object.keys(anime).length) throw new Error("No skip segments");
      const clean = introDb ? Object.fromEntries(Object.entries(introDb).filter(([, v]) => v != null)) : {};
      return { intro: null, recap: null, outro: null, postCredits: null, ...anime, ...clean } as SkipSegments;
    },
    staleTime: 60 * 60_000, retry: 1, enabled: lookUp,
  });

  const [fromFile, setFromFile] = useState<Partial<SkipSegments>>({});
  useEffect(() => {
    if (!media || !isMpv(media)) return setFromFile({});
    const sync = () => setFromFile(segmentsFromChapters(media.chapters, media.duration));
    sync();
    return bindMediaEvents(media, ["chapters", "loadedmetadata", "durationchange"], sync);
  }, [media]);

  const segments = useMemo<SkipSegments | undefined>(
    () => (!preferFile || !Object.keys(fromFile).length ? online : ({ intro: null, recap: null, outro: null, postCredits: null, ...online, ...fromFile } as SkipSegments)),
    [online, fromFile, preferFile],
  );

  const kind = useMediaTime(media, (m) => activeKind(segments, m.current));
  const active = useMemo(() => (segments && kind ? skipFor(segments, kind) : null), [segments, kind, tr]);
  const autoSkipped = useRef(new Set<string>());
  const skipTo = useCallback((a: ActiveSkip | null) => { if (a) seekTo(a.span.end + 0.05); }, [seekTo]);

  const { intro: skipIntro, recap: skipRecap } = autoSkip;
  const [counting, setCounting] = useState<string | null>(null);
  const key = active ? `${active.kind}@${active.span.start}` : null;
  const autoLabel = active?.kind === "intro" ? tr("player.skip.introSkipped") : tr("player.skip.recapSkipped");
  useEffect(() => {
    if (!started || !active || !key || active.kind === "credits" || !(active.kind === "intro" ? skipIntro : skipRecap) || autoSkipped.current.has(key)) return;
    autoSkipped.current.add(key);
    if (autoSkipDelay > 0) return setCounting(key);
    skipTo(active); onAutoSkipped(autoLabel);
  }, [skipIntro, skipRecap, started, active, key, autoSkipDelay, autoLabel, skipTo, onAutoSkipped]);

  const countdown = key && counting === key ? autoSkipDelay : 0;
  const finishCountdown = useCallback(() => { if (!countdown) return; setCounting(null); skipTo(active); onAutoSkipped(autoLabel); }, [countdown, active, autoLabel, skipTo, onAutoSkipped]);

  return {
    segments, active, countdown, finishCountdown,
    cancelCountdown: useCallback(() => setCounting(null), []),
    skipActive: useCallback(() => { setCounting(null); skipTo(active); }, [skipTo, active]),
  };
}

function segmentsFromChapters(chapters: MpvChapter[], duration: number): Partial<SkipSegments> {
  const out: Partial<SkipSegments> = {};
  let opening: Span | undefined;
  chapters.forEach((c, i) => {
    const name = c.title?.trim().replace(/^\d+[.)\s-]+/, "").trim();
    const end = chapters[i + 1]?.time ?? (Number.isFinite(duration) ? duration : NaN);
    if (!name || !(end > c.time)) return;
    const span = { start: c.time, end };
    if (OPENING_NAME.test(name)) opening ??= span;
    else if (INTRO_NAME.test(name)) out.intro ??= span;
    else if (RECAP_NAME.test(name)) out.recap ??= span;
    else if (OUTRO_NAME.test(name) && Number.isFinite(duration) && duration >= 60 && c.time >= duration * 0.7) out.outro ??= span;
  });
  if (opening) out.intro = opening;
  return out;
}

function activeKind(s: SkipSegments | undefined, t: number): ActiveSkip["kind"] | null {
  if (!s) return null;
  const within = (sp?: Span | null) => !!sp && t >= sp.start && t < sp.end - MIN_LEFT;
  const inCredits = !!s.postCredits && !!s.outro && t >= s.outro.start && t < Math.min(s.outro.end, s.postCredits.start) - MIN_LEFT;
  return within(s.intro) ? "intro" : within(s.recap) ? "recap" : inCredits ? "credits" : null;
}

const skipFor = (s: SkipSegments, kind: ActiveSkip["kind"]): ActiveSkip =>
  kind === "intro" ? { kind, label: t("player.skipIntro"), span: s.intro! }
  : kind === "recap" ? { kind, label: t("player.skipRecap"), span: s.recap! }
  : { kind, label: t("player.skip.postCredits"), span: { start: s.outro!.start, end: s.postCredits!.start } };

export function SkipButton({ active, onSkip, onCancel, chromeVisible, countdown = 0, paused = false, onCountdownEnd, glyph }: {
  active: ActiveSkip | null; onSkip: () => void; onCancel?: () => void; chromeVisible: boolean;
  countdown?: number; paused?: boolean; onCountdownEnd?: () => void; glyph?: ReactNode;
}) {
  const tr = useT();
  const [shown, setShown] = useState<ActiveSkip | null>(active);
  useEffect(() => { if (active) setShown(active); }, [active]);
  const segment = active ? `${active.kind}@${active.span.start}` : null;
  const [alone, setAlone] = useState(segment);
  useEffect(() => {
    if (!segment) return;
    setAlone(segment);
    const timer = setTimeout(() => setAlone(null), SKIP_ALONE_MS);
    return () => clearTimeout(timer);
  }, [segment]);
  const visible = !!active && (chromeVisible || alone === segment || (countdown > 0 && !paused));
  const button = useRef<HTMLButtonElement>(null);
  useHandFocus(button, !visible);

  return (
    <div className="skip-controls" data-visible={visible}>
      {visible && countdown > 0 && onCancel && (
        <Tip content={tr("player.skip.watchWithoutSkipping")} side="top">
          <button type="button" className="skip-cancel" aria-label={tr("player.skip.cancelAutoSkipAria")} onClick={(e) => { e.stopPropagation(); onCancel(); }}><Close size={16} /></button>
        </Tip>
      )}
      <Tip content={tr("common.skip")} shortcut={shortcutText("skip")} side="top" disabled={!visible}>
        <button ref={button} className="skip-button" data-visible={visible} data-segment={!!active} tabIndex={visible ? 0 : -1} inert={!visible} onClick={(e) => { e.stopPropagation(); onSkip(); }}>
          {countdown > 0 && <span key={segment} className="skip-countdown" data-paused={paused} style={{ animationDuration: `${countdown}s` }} onAnimationEnd={onCountdownEnd} aria-hidden />}
          {shown?.label ?? tr("common.skip")}{glyph ?? <SkipForward size={18} fill="currentColor" strokeWidth={2.25} />}
        </button>
      </Tip>
    </div>
  );
}
