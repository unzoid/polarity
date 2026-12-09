import { motion, useIsPresent } from "motion/react";
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { osName } from "../../lib/platform";
import { failedStage, formatReport, STAGE_LABEL, type StartStep } from "../../lib/playback";
import { WATCH_LOG, watchLog } from "../../lib/playback/watchLog";
import { usePrefs } from "../../lib/settings/prefs";
import { ease, imageBroken, markImageBroken, prefersReducedMotion, useNameWait } from "../../lib/ui";
import { appVersion } from "../../lib/updater";
import { ChevronDown, Instant, Sources, Trailer as TrailerIcon } from "../icons";
import { Img } from "../Img";
import { useLogoChoice } from "../TitleLogo";
import { Button } from "../ui/Button";
import type { useSource } from "./useSource";
import { watchLogText } from "./useWatchLog";

const FILL = { searching: 34, resolving: 66, starting: 92, done: 100 } as const;
const STAGE_FLOOR = { searching: 20, resolving: 46, starting: 74 } as const;
const MAX_CREEP_TICKS = 10, LONG_NAME = 24, STEPS_SHOWN = 5;

export function PlayerStatus({
  state, error, logo, logos, artPending = false, name, episode, background, steps, backend, onSources, onSettings, onRetry, onFix, fixDetail, diagnosisNote, onYouTube,
}: {
  state: ReturnType<typeof useSource>["state"]; error: string | null; logo?: string; logos?: string[]; artPending?: boolean;
  name?: string; episode?: string; background?: string; steps: StartStep[]; backend: string;
  onSources?: () => void; onSettings?: (page: "sources" | "addons") => void; onRetry?: () => void;
  /** What the fix does, shown beside "Fix Playback". */
  onFix?: () => void; fixDetail?: string; diagnosisNote?: string; onYouTube?: () => void;
}) {
  const isPresent = useIsPresent();
  const [, setBroken] = useState(0);
  const candidate = logo && !imageBroken(logo) ? logo : undefined;
  const choice = useLogoChoice(candidate, logos);
  const shown = typeof choice === "object" ? choice : undefined;
  const mark = shown && !imageBroken(shown.src) ? shown.src : undefined;
  const look = shown?.look === "as-is" ? undefined : shown?.look;
  const waiting = useNameWait(artPending && !logo, name ?? "");
  const hidden = !mark && (waiting || (!!candidate && choice === undefined));
  const failed = state.status === "failed" || !!error;
  const stageAt = failed ? failedStage(steps) : undefined;
  const [log, setLog] = useState(false);
  const { loadingDetails } = usePrefs();

  const markRef = useRef<HTMLDivElement>(null);
  const stage = state.status === "searching" ? "searching" : state.status === "resolving" || state.status === "notice" ? "resolving" : "starting";
  const floor = STAGE_FLOOR[stage], ceiling = FILL[stage], stepFraction = Math.min(0.25, steps.length * 0.03);
  const baseFill = failed ? 0 : !isPresent ? FILL.done : Math.round(floor + (ceiling - floor) * stepFraction);

  useEffect(() => {
    const el = markRef.current;
    if (!el || failed || !isPresent || prefersReducedMotion()) return;
    let tick = 0, timer = 0;
    const step = () => {
      tick++;
      el.style.setProperty("--fill", `${Math.round(floor + (ceiling - floor) * Math.min(1, 1 - Math.exp(-tick * 0.28) + stepFraction))}%`);
      if (tick < MAX_CREEP_TICKS && el.isConnected) timer = window.setTimeout(step, 600);
    };
    timer = window.setTimeout(step, 600);
    return () => window.clearTimeout(timer);
  }, [stage, floor, ceiling, stepFraction, failed, isPresent]);

  const settingsPage = onSettings && state.status === "failed" ? state.settings : undefined;
  // Try Again leads only when nothing else can; otherwise it sits with the quieter actions.
  const retryMain = !!onRetry && !onFix && !onSources && !onYouTube && !settingsPage;

  const message = failed ? (error ?? (state.status === "failed" ? state.reason : ""))
    : stage === "searching" ? "Finding the best source"
    : stage === "resolving" ? `Connecting${(state.status === "resolving" || state.status === "notice") && state.label ? ` · ${state.label}` : ""}`
    : "Starting";

  return (
    <motion.div className="player-status" data-failed={failed} data-exiting={(!isPresent && !failed) || undefined} exit={{ opacity: 0, transition: { duration: 0.42, ease: ease.out } }}>
      {background && <Img src={background} alt="" className="player-status-bg" />}
      <div className="player-status-content">
        <div ref={markRef} className="load-mark" data-long={!mark && (name?.length ?? 0) > LONG_NAME} data-name-wait={hidden ? "" : undefined} style={{ "--fill": `${baseFill}%` } as CSSProperties}>
          {mark ? (
            <>
              <img src={mark} alt={name ?? ""} className="load-mark-base" data-logo-look={look} onError={() => { markImageBroken(mark); setBroken((n) => n + 1); }} />
              <img src={mark} alt="" aria-hidden className="load-mark-fill" data-logo-look={look} />
            </>
          ) : (
            <><span className="load-mark-base load-mark-text">{name}</span><span aria-hidden className="load-mark-fill load-mark-text">{name}</span></>
          )}
        </div>
        {episode && <p className="player-status-kicker">{episode}</p>}
        <p key={message} className="player-status-message t-callout" role="status">{message}</p>
        {failed && (stageAt || diagnosisNote || steps.length > 0) && (
          <div className="player-status-meta">
            {stageAt && <p className="player-status-where t-caption">Failed at {STAGE_LABEL[stageAt]}</p>}
            {diagnosisNote && <p className="player-status-where t-caption">{diagnosisNote}</p>}
            {steps.length > 0 && (
              <button type="button" className="player-status-log t-caption" aria-expanded={log} onClick={() => setLog((v) => !v)}>
                {log ? "Hide Steps" : "Show Steps"}<ChevronDown size={14} />
              </button>
            )}
          </div>
        )}
        {(failed ? log : loadingDetails) && <StartSteps steps={steps} all={failed} />}
        {failed && (
          <div className="player-status-actions">
            <div className="player-status-main">
              {onFix && (
                <Button variant="primary" onClick={onFix} autoFocus={!onSources}>
                  <Instant size={17} /> Fix Playback{fixDetail && <span className="player-status-fix-detail">{fixDetail}</span>}
                </Button>
              )}
              {onSources && <Button variant={onFix ? "glass" : "primary"} onClick={onSources} autoFocus><Sources size={17} /> Choose Another Source</Button>}
              {retryMain && <Button variant="primary" onClick={onRetry} autoFocus>Try Again</Button>}
              {settingsPage && <Button variant="glass" onClick={() => onSettings!(settingsPage)}>{settingsPage === "addons" ? "Open Add-ons" : "Open Settings"}</Button>}
              {onYouTube && <Button variant="primary" onClick={onYouTube} autoFocus><TrailerIcon size={17} /> Open in YouTube</Button>}
            </div>
            <div className="player-status-more">
              {onRetry && !retryMain && <button type="button" className="player-status-link" onClick={onRetry}>Try Again</button>}
              <CopyBtn label="Copy Details" getText={async () => formatReport(steps, { app: await appVersion().catch(() => "unknown"), platform: osName, backend, outcome: message, stage: stageAt })} />
              {WATCH_LOG && watchLog && <CopyBtn label="Copy Watch Log" getText={() => watchLogText(backend)} />}
            </div>
          </div>
        )}
      </div>
    </motion.div>
  );
}

function StartSteps({ steps, all }: { steps: StartStep[]; all: boolean }) {
  const list = useRef<HTMLOListElement>(null), shown = all ? steps : steps.slice(-STEPS_SHOWN);
  useLayoutEffect(() => { if (list.current) list.current.scrollTop = list.current.scrollHeight; }, [shown.length, all]);
  if (!shown.length) return null;
  return (
    <ol ref={list} className="player-steps" data-all={all} aria-label="Loading steps">
      {shown.map((s, i) => (
        <li key={steps.length - shown.length + i} data-tone={s.tone} data-current={!all && i === shown.length - 1}>
          <span className="player-step-time">{(s.at / 1000).toFixed(1)}s</span><span className="player-step-text">{s.text}</span>
        </li>
      ))}
    </ol>
  );
}

function CopyBtn({ label, getText }: { label: string; getText: () => Promise<string> }) {
  const [copied, setCopied] = useState<"yes" | "no" | null>(null);
  return (
    <button type="button" className="player-status-link" onClick={() => { void getText().then((t) => navigator.clipboard.writeText(t)).then(() => setCopied("yes"), () => setCopied("no")); window.setTimeout(() => setCopied(null), 2500); }}>
      {copied === "yes" ? "Copied" : copied === "no" ? "Couldn't copy" : label}
    </button>
  );
}
