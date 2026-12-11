import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../lib/api";
import { playContext } from "../../lib/anime";
import { errorMessage } from "../../lib/errors";
import { runtimeSeconds } from "../../lib/format";
import { downloadedStream, isLocalFile, parseVideoId, useDownloads } from "../../lib/library";
import { isFileId } from "../../lib/localFiles";
import { refreshStreams, TIER, useMeta, usePartialStreams, useProgress, useSettings, useStreams } from "../../lib/net";
import { isLinkId, sameFile, type StreamHint } from "../../lib/party";
import { batterySaver, on, onMobileData, torrentsPlayHere } from "../../lib/platform";
import {
  airedAt, askedLine, autoPickOrder, clearBingeGroup, describeStream, describeTorrent, findWrongTitles, firstReady,
  knownReadiness, noneFound, noSources, recordFail, recordTry, rememberBingeGroup, savedDownload, savedSource,
  torrentBlocked, torrentLimits, useMatchContext, useTitleSettings, wantedTitleOf,
  type SourceKind, type TorrentStep,
} from "../../lib/playback";
import { getPrefs, setPrefs } from "../../lib/settings";
import type { ContentType, Playable, Progress, RankedStream, Stream, StreamsResult } from "../../lib/types";
import type { LogStep } from "./useStartLog";

export type SourceState =
  | { status: "searching" }
  | { status: "resolving"; stream: Stream; label?: string }
  | { status: "notice"; stream: Stream; label?: string }
  | { status: "ready"; stream: Stream; url: string; label?: string }
  | { status: "failed"; reason: string; settings?: "sources" | "addons" };

interface Candidate { stream: Stream; label?: string; addon?: string; group?: string | null; }
let torrentSteps = (Math.floor(Date.now() / 1000) & 0x3fffff) * 256;

export const META_WAIT_MS = 150;
export const PARTIAL_GRACE_MS = 700;
export const TORRENT_OPEN_NO_PEERS_MS = 15_000;

const YOUTUBE_ID_RE = /^[A-Za-z0-9_-]{11}$/;
const HTTP_URL_RE = /^https?:\/\//i;

/** Mirrors `src-tauri/src/commands.rs::resolve` for non-local streams, avoiding an IPC round-trip. */
export function resolveStreamSync(stream: Stream): Playable | null {
  if (stream.url) {
    if (isLocalFile(stream.url)) return null;
    return { kind: "url", url: stream.url };
  }
  if (stream.infoHash) return { kind: "torrent" };
  if (stream.ytId) {
    return YOUTUBE_ID_RE.test(stream.ytId)
      ? { kind: "external", url: `https://www.youtube.com/watch?v=${stream.ytId}` }
      : { kind: "unsupported", reason: "This stream's YouTube id isn't valid." };
  }
  if (stream.externalUrl) return { kind: "external", url: stream.externalUrl };
  return { kind: "unsupported", reason: "This stream has no playable source." };
}

export function episodeHintFor(videoId: string): { season?: number; episode?: number; absolute?: number[] } | undefined {
  const parsed = parseVideoId(videoId);
  const abs = playContext.absolute(videoId);
  const hint: { season?: number; episode?: number; absolute?: number[] } = {};
  if (parsed?.season !== undefined) hint.season = parsed.season;
  if (parsed?.episode !== undefined) hint.episode = parsed.episode;
  if (abs !== undefined) hint.absolute = [abs];
  return hint.season !== undefined || hint.episode !== undefined || hint.absolute !== undefined ? hint : undefined;
}

function sameCandidateStream(a: Stream, b: Stream): boolean {
  if (a === b) return true;
  if (a.url && b.url) return a.url === b.url;
  if (a.infoHash && b.infoHash) return a.infoHash.toLowerCase() === b.infoHash.toLowerCase() && (a.fileIdx ?? null) === (b.fileIdx ?? null);
  if (a.ytId && b.ytId) return a.ytId === b.ytId;
  return false;
}

function orderCandidates(
  ranked: RankedStream[],
  first: RankedStream | undefined,
  torrentsBlocked: boolean,
): Candidate[] {
  const merged = first ? [first, ...ranked.filter((r) => r !== first)] : ranked;
  const playable = torrentsBlocked ? merged.filter((r) => !r.stream.infoHash) : merged;
  const chosen = playable.length > 0 ? playable : merged;
  return chosen.slice(0, 5).map((s) => ({ stream: s.stream, label: s.label, addon: s.addon, group: s.quality.source }));
}

export function useSource(
  type: ContentType, metaId: string, videoId: string, picked: Stream | undefined,
  prefer: StreamHint | undefined, log: LogStep, started: () => boolean = () => false,
) {
  const qc = useQueryClient();
  const progress = useProgress(metaId);
  const [saved, setSaved] = useState<Progress | null | undefined>(undefined);
  const [savedProgress, setSavedProgress] = useState<readonly Progress[] | undefined>(undefined);
  useEffect(() => {
    if (saved !== undefined) return;
    if (progress.data) {
      setSaved(progress.data.find((p) => p.videoId === videoId) ?? null);
      setSavedProgress(progress.data);
    } else if (progress.isError) {
      setSaved(null);
      setSavedProgress([]);
    }
  }, [progress.data, progress.isError, saved, videoId]);

  const downloads = useDownloads();
  const [skipPicked, setSkipPicked] = useState(false);
  const skippedPickedRef = useRef<Stream | undefined>(undefined);
  useEffect(() => {
    setSkipPicked(false);
    skippedPickedRef.current = undefined;
  }, [picked, videoId]);
  const activePicked = skipPicked ? undefined : picked;
  const resumeLocal = useMemo(() => savedDownload(saved, { metaId, videoId }, downloadedStream(downloads.data, videoId)), [saved, metaId, videoId, downloads.data]);
  const needsRanking = !activePicked && !resumeLocal;
  const titled = !isLinkId(metaId) && !isFileId(metaId);
  const streams = useStreams(type, needsRanking ? videoId : undefined);
  const partial = usePartialStreams(type, needsRanking ? videoId : undefined);
  const settingsQuery = useSettings();
  const { settings } = useTitleSettings(type, videoId);
  const { data: meta, isPending: metaPending } = useMeta(type, metaId, needsRanking && titled);
  const wantedTitle = useMemo(() => wantedTitleOf(meta, videoId, saved?.name), [meta, videoId, saved?.name]);
  const match = useMatchContext(settings, runtimeSeconds(meta?.runtime), airedAt(meta, videoId), meta?.details?.originalLanguage, wantedTitle);
  const matchRef = useRef(match); matchRef.current = match;
  const logRef = useRef(log); logRef.current = log;
  useEffect(() => { if (needsRanking) logRef.current("Asking your add-ons for sources", "info", "sources"); }, [needsRanking]);

  // Bounded wait for meta so fast cached streams still get wantedTitle/runtime/aired without stalling on slow networks.
  const [metaWaitDone, setMetaWaitDone] = useState(() => !titled || !metaPending || !!meta);
  useEffect(() => {
    if (!titled || !metaPending || meta) { setMetaWaitDone(true); return; }
    setMetaWaitDone(false);
    const t = window.setTimeout(() => setMetaWaitDone(true), META_WAIT_MS);
    return () => window.clearTimeout(t);
  }, [titled, metaPending, meta, videoId]);

  const [candidates, setCandidates] = useState<Candidate[] | null>(null);
  const candidatesRef = useRef<Candidate[] | null>(candidates);
  candidatesRef.current = candidates;
  const [attempt, setAttempt] = useState(0);
  const [state, setState] = useState<SourceState>({ status: "searching" });
  const startedNow = useRef(started); startedNow.current = started;
  const none = useRef<{ reason: string; settings?: "sources" | "addons" } | undefined>(undefined);
  const pickedFrom = useRef<{ answer: StreamsResult; hadMeta: boolean; fromPartial: boolean } | null>(null);
  const answer = streams.isStale && streams.isFetching ? undefined : streams.data;

  // P1: Allow a fast partial addon batch to start playback after a short grace window instead of blocking on an 8s dead addon.
  const [partialReady, setPartialReady] = useState(false);
  const partialTimer = useRef<number | undefined>(undefined);
  const partialAnalysis = useMemo(() => {
    if (candidates || answer || !partial?.streams.length) return null;
    const isBlocked = !!torrentBlocked(getPrefs(), onMobileData(), torrentsPlayHere);
    const wrongTitles = findWrongTitles(partial.streams, match.wantedTitle);
    const ranked = autoPickOrder(partial.streams, settings, metaId, match, { torrentsBlocked: isBlocked, wrongTitles });
    const playable = ranked.some((r) => !isBlocked || !r.stream.infoHash);
    const topDirect = ranked.find(
      (r) => !r.otherEpisode && !wrongTitles.has(r) && !r.quality.lowQualitySource && !!r.stream.url && HTTP_URL_RE.test(r.stream.url),
    );
    return { playable, wrongTitles, ranked, isBlocked, topDirect };
  }, [candidates, answer, partial, settings, metaId, match]);
  const hasPlayablePartial = partialAnalysis?.playable ?? false;

  const partialImmediate = useMemo(() => {
    if (!hasPlayablePartial || !partial || !partialAnalysis) return false;
    const { wrongTitles } = partialAnalysis;
    if (partial.waiting && partial.waiting.length === 0) return true;
    if (prefer && partial.streams.some((r) => sameFile(r.stream, prefer))) return true;
    if (!prefer && saved?.stream && savedSource(saved, { metaId, videoId }, partial.streams, wrongTitles)) return true;
    return partial.streams.some(
      (r) => !r.otherEpisode && !wrongTitles.has(r) && !r.quality.lowQualitySource && r.stream.url && knownReadiness(r.stream.url)?.state === "ready",
    );
  }, [hasPlayablePartial, partial, partialAnalysis, prefer, saved, metaId, videoId]);

  // O15: Probe top playable direct partial candidate during the grace window so readiness confirmation fires immediately (<200ms).
  const topDirectCandidate = !candidates && !answer && !partialImmediate && !partialReady ? partialAnalysis?.topDirect : undefined;
  const topDirectRef = useRef<RankedStream | undefined>(topDirectCandidate);
  topDirectRef.current = topDirectCandidate;
  const topDirectUrl = topDirectCandidate?.stream.url;
  useEffect(() => {
    if (!topDirectUrl || !topDirectRef.current) return;
    if (knownReadiness(topDirectUrl)) return;
    const ac = new AbortController();
    void firstReady([topDirectRef.current], ac.signal, TIER.critical).then((hit) => {
      if (ac.signal.aborted || !hit) return;
      if (partialTimer.current !== undefined) {
        window.clearTimeout(partialTimer.current);
        partialTimer.current = undefined;
      }
      setPartialReady(true);
    });
    return () => ac.abort();
  }, [topDirectUrl]);

  useEffect(() => {
    if (candidates || answer || !hasPlayablePartial) {
      if (partialTimer.current !== undefined) { window.clearTimeout(partialTimer.current); partialTimer.current = undefined; }
      return;
    }
    if (partialImmediate) {
      if (partialTimer.current !== undefined) { window.clearTimeout(partialTimer.current); partialTimer.current = undefined; }
      setPartialReady(true);
      return;
    }
    if (!partialReady && partialTimer.current === undefined) {
      partialTimer.current = window.setTimeout(() => {
        partialTimer.current = undefined;
        setPartialReady(true);
      }, PARTIAL_GRACE_MS);
    }
  }, [candidates, answer, hasPlayablePartial, partialImmediate, partialReady]);

  useEffect(() => () => {
    if (partialTimer.current !== undefined) {
      window.clearTimeout(partialTimer.current);
      partialTimer.current = undefined;
    }
  }, []);

  const effectiveAnswer = answer ?? (partialReady && partial?.streams.length ? partial : undefined);

  useEffect(() => {
    if (candidates) return;
    if (activePicked) { logRef.current("Using the source you picked", "info", "sources"); return setCandidates([{ stream: activePicked }]); }
    if (!prefer) {
      if (saved === undefined || (saved?.stream && downloads.isPending)) return;
      if (resumeLocal) { logRef.current("Resuming with this episode's download, the source it was last played from", "info", "sources"); return setCandidates([{ stream: resumeLocal }]); }
    }
    if (effectiveAnswer) {
      if (settingsQuery.isPending && !settings) return;
      if (titled && metaPending && !meta && !metaWaitDone) return;
      const reusePartial = effectiveAnswer === partial && partialAnalysis !== null;
      const isBlocked = reusePartial ? partialAnalysis.isBlocked : !!torrentBlocked(getPrefs(), onMobileData(), torrentsPlayHere);
      const { streams: all, failed, hidden = 0, asked, ids } = effectiveAnswer;
      const wrongTitles = reusePartial ? partialAnalysis.wrongTitles : findWrongTitles(all, matchRef.current.wantedTitle);
      const ranked = reusePartial ? partialAnalysis.ranked : autoPickOrder(all, settings, metaId, matchRef.current, { torrentsBlocked: isBlocked, wrongTitles });
      const same = prefer ? all.find((r) => sameFile(r.stream, prefer)) : undefined;
      const addons = new Set(all.map((r) => r.addon)).size, filtered = all.length - ranked.length + hidden, found = all.length + hidden;
      if (asked) logRef.current(askedLine(asked, ids ?? [videoId]), asked.length ? "info" : "warn", "sources");
      if (found || !asked) logRef.current(`Found ${found} source${found === 1 ? "" : "s"} from ${addons} add-on${addons === 1 ? "" : "s"}${filtered > 0 ? `; ${filtered} left out by your source filters` : ""}`, all.length ? "ok" : "warn", "sources");
      else if (asked.length > failed.length) logRef.current(noneFound(asked.length), "warn", "sources");
      if (failed.length) logRef.current(`No answer from: ${failed.join(", ")}`, "warn", "sources");
      none.current = noSources({ asked: asked?.length, answered: asked ? asked.length - failed.length : undefined, found, filtered });
      const others = all.filter((r) => r.otherEpisode).length;
      if (others) logRef.current(`${others} of them ${others === 1 ? "is a file" : "are files"} of another episode, left for last and not tried`, "info", "sources");
      if (wrongTitles.size) logRef.current(`${wrongTitles.size} of them ${wrongTitles.size === 1 ? "names" : "name"} another title, left for last and not tried`, "info", "sources");
      if (same) logRef.current("Using the watch party's file", "info", "sources");
      const resume = prefer ? undefined : savedSource(saved, { metaId, videoId }, all, wrongTitles);
      if (saved?.stream && !prefer) logRef.current(resume ? `Resuming with the source this was last played from (${videoId})` : `The source this was last played from isn't among the sources for ${videoId}: choosing again`, resume ? "info" : "warn", "sources");
      const skipped = skippedPickedRef.current;
      const nonSkipped = skipped ? ranked.filter((r) => !sameCandidateStream(r.stream, skipped)) : ranked;
      const pickPool = nonSkipped.length > 0 ? nonSkipped : ranked;
      const first = same ?? (resume && (!skipped || !sameCandidateStream(resume.stream, skipped)) ? resume : undefined);
      pickedFrom.current = { answer: effectiveAnswer, hadMeta: !!meta, fromPartial: effectiveAnswer !== answer };
      setCandidates(orderCandidates(pickPool, first, isBlocked));
    } else if (streams.isError && !streams.isFetching) {
      logRef.current(`Couldn't ask the add-ons: ${errorMessage(streams.error)}`, "fail", "sources");
      setCandidates([]);
    }
  }, [
    candidates, activePicked, prefer, saved, resumeLocal, downloads.isPending, effectiveAnswer, partial, partialAnalysis,
    streams.isError, streams.isFetching, streams.error, settings, settingsQuery.isPending,
    titled, meta, metaPending, metaWaitDone, metaId, videoId,
  ]);

  // Merge full `answer` into candidates when playback started from an early `partial` batch,
  // preserving active/tried attempts while appending newly arrived healthy failover candidates.
  useEffect(() => {
    const snap = pickedFrom.current;
    if (!snap || !snap.fromPartial || !answer || !candidates) return;
    const isBlocked = !!torrentBlocked(getPrefs(), onMobileData(), torrentsPlayHere);
    const all = answer.streams;
    const wrongTitles = findWrongTitles(all, matchRef.current.wantedTitle);
    const ranked = autoPickOrder(all, settings, metaId, matchRef.current, { torrentsBlocked: isBlocked, wrongTitles });
    const same = prefer ? all.find((r) => sameFile(r.stream, prefer)) : undefined;
    const resume = prefer ? undefined : savedSource(saved, { metaId, videoId }, all, wrongTitles);
    const skipped = skippedPickedRef.current;
    const nonSkipped = skipped ? ranked.filter((r) => !sameCandidateStream(r.stream, skipped)) : ranked;
    const pickPool = nonSkipped.length > 0 ? nonSkipped : ranked;
    const first = same ?? (resume && (!skipped || !sameCandidateStream(resume.stream, skipped)) ? resume : undefined);
    const fresh = orderCandidates(pickPool, first, isBlocked);
    pickedFrom.current = { answer, hadMeta: snap.hadMeta || !!meta, fromPartial: false };
    const prev = candidates;
    const kept = prev.slice(0, attempt + 1);
    const merged = [...kept];
    for (const c of fresh) {
      if (merged.length >= kept.length + 5) break;
      if (!merged.some((k) => sameCandidateStream(k.stream, c.stream))) merged.push(c);
    }
    const changed = merged.length !== prev.length || !merged.every((c, i) => c === prev[i]);
    if (changed) {
      candidatesRef.current = merged;
      setCandidates(merged);
    }
    if (!halted.current && failedTailRef.current && merged.length > prev.length) {
      failedTailRef.current = false;
      setAttempt(prev.length);
    }
  }, [answer, candidates, attempt, settings, metaId, prefer, saved, videoId, meta]);

  // C6 fallback: if meta arrived after the 150ms grace window while playback hasn't started yet, re-rank unstarted candidates cleanly.
  useEffect(() => {
    const snap = pickedFrom.current;
    if (!snap || snap.hadMeta || !meta || !candidates || startedNow.current()) return;
    snap.hadMeta = true;
    const sourceAnswer = answer ?? snap.answer;
    if (answer) snap.answer = answer;
    const all = sourceAnswer.streams;
    const wrongTitles = findWrongTitles(all, matchRef.current.wantedTitle);
    const currentStream = candidates[attempt]?.stream;
    const currentIsWrong = !!currentStream && all.some((r) => r.stream === currentStream && wrongTitles.has(r));
    if (!currentIsWrong) return;
    const isBlocked = !!torrentBlocked(getPrefs(), onMobileData(), torrentsPlayHere);
    const ranked = autoPickOrder(all, settings, metaId, matchRef.current, { torrentsBlocked: isBlocked, wrongTitles });
    const same = prefer ? all.find((r) => sameFile(r.stream, prefer)) : undefined;
    const resume = prefer ? undefined : savedSource(saved, { metaId, videoId }, all, wrongTitles);
    const skipped = skippedPickedRef.current;
    const nonSkipped = skipped ? ranked.filter((r) => !sameCandidateStream(r.stream, skipped)) : ranked;
    const pickPool = nonSkipped.length > 0 ? nonSkipped : ranked;
    const first = same ?? (resume && (!skipped || !sameCandidateStream(resume.stream, skipped)) ? resume : undefined);
    failedTailRef.current = false;
    setAttempt(0);
    setCandidates(orderCandidates(pickPool, first, isBlocked));
  }, [meta, answer, candidates, attempt, settings, metaId, prefer, saved, videoId]);

  const noticeAnswer = useRef<((play: boolean) => void) | undefined>(undefined);
  const halted = useRef(false);
  const failedTailRef = useRef(false);

  const candidatesReady = candidates !== null;
  const activeCandidate = candidates?.[attempt];

  useEffect(() => {
    if (!candidatesReady) return;
    failedTailRef.current = false;
    const candidate = activeCandidate;
    const total = candidatesRef.current?.length ?? 0;
    if (!candidate) {
      const empty = none.current ?? noSources({ found: 0, filtered: 0 });
      const reason = total ? "None of the sources could be played." : empty.reason;
      if (!total) logRef.current(reason, "fail", "sources");
      failedTailRef.current = true;
      return setState({ status: "failed", reason, ...(!total && empty.settings && { settings: empty.settings }) });
    }
    let cancelled = false, torrent = false;
    let activeStepId: number | undefined;
    let openTimer: number | undefined;
    const name = [candidate.label, candidate.addon].filter(Boolean).join(" · ");
    logRef.current(`Source ${attempt + 1} of ${total}${name ? `: ${name}` : ""}`, "info", "link");
    const blocked = candidate.stream.infoHash ? torrentBlocked(getPrefs(), onMobileData(), torrentsPlayHere) : null;
    if (blocked) {
      if (attempt + 1 < (candidatesRef.current?.length ?? 0)) {
        logRef.current(blocked.settings ? "A torrent on mobile data: passed over (Settings → Sources)" : `${blocked.reason} Passed over.`, "warn", "link");
        return setAttempt(attempt + 1);
      }
      logRef.current(blocked.reason, "fail", "link");
      failedTailRef.current = true;
      return setState({ status: "failed", reason: blocked.reason, ...(blocked.settings && { settings: "sources" as const }) });
    }
    setState({ status: "resolving", ...candidate });
    recordTry(candidate);
    const fail = (reason: string) => {
      recordFail(candidate);
      clearBingeGroup(metaId, candidate.stream.behaviorHints?.bingeGroup);
      logRef.current(reason, "fail", "link");
      if (!halted.current && attempt + 1 < (candidatesRef.current?.length ?? 0)) { logRef.current("Trying the next source", "warn", "link"); setAttempt(attempt + 1); }
      else { failedTailRef.current = true; setState({ status: "failed", reason }); }
    };
    let unlisten: Promise<() => void> | undefined, unlistenStop: Promise<() => void> | undefined;
    const ready = (url: string) => { rememberBingeGroup(metaId, candidate.stream.behaviorHints?.bingeGroup); setState({ status: "ready", url, ...candidate }); };
    const syncPlayable = resolveStreamSync(candidate.stream);
    const resolved = syncPlayable ? Promise.resolve(syncPlayable) : api.resolveStream(candidate.stream);
    resolved.then(async (p: Playable) => {
      if (cancelled) return;
      if (p.kind === "url") { logRef.current(`Link: ${describeStream(candidate.stream, p.url)}`, "info", "link"); ready(p.url); }
      else if (p.kind === "torrent") {
        if (getPrefs().torrentNotice) {
          setState({ status: "notice", ...candidate });
          const play = await new Promise<boolean>((resolve) => (noticeAnswer.current = resolve));
          noticeAnswer.current = undefined;
          if (cancelled || !play) return;
          setState({ status: "resolving", ...candidate });
        }
        logRef.current(`Link: ${describeStream(candidate.stream)}`, "info", "link");
        const stepId = ++torrentSteps;
        activeStepId = stepId;
        let hasConnectedPeers = false;
        unlisten = on<{ id: number; step: TorrentStep }>("player://torrent", (e) => {
          if (cancelled || e.id !== stepId) return;
          if (e.step.kind === "metadata" || (e.step.kind === "peers" && e.step.connected > 0)) {
            hasConnectedPeers = true;
            if (openTimer !== undefined) { window.clearTimeout(openTimer); openTimer = undefined; }
          }
          if (e.step.kind === "peers" && startedNow.current()) return;
          const { text, tone, stage, key } = describeTorrent(e.step);
          logRef.current(text, tone, stage, key);
        });
        unlistenStop = on("player://torrent-stopped", () => {
          if (cancelled) return;
          halted.current = true;
          const reason = "Torrent playback stopped while Polarity was in the background. Play it again to go on from where you were.";
          logRef.current(reason, "fail", "player"); setState({ status: "failed", reason });
        });
        const limits = torrentLimits(getPrefs(), batterySaver());
        torrent = true;
        openTimer = window.setTimeout(() => {
          openTimer = undefined;
          if (cancelled || hasConnectedPeers) return;
          cancelled = true;
          void api.torrentClose(limits, stepId).catch(() => {});
          fail("No peers responded for this torrent in time.");
        }, TORRENT_OPEN_NO_PEERS_MS);
        const { url } = await api.torrentOpen(candidate.stream, limits, stepId, episodeHintFor(videoId));
        if (openTimer !== undefined) { window.clearTimeout(openTimer); openTimer = undefined; }
        if (cancelled) {
          void api.torrentClose(limits, stepId).catch(() => {});
          return;
        }
        ready(url);
      } else fail(p.kind === "unsupported" ? p.reason : "This source opens outside the player.");
    }).catch((e) => {
      if (openTimer !== undefined) { window.clearTimeout(openTimer); openTimer = undefined; }
      if (!cancelled) fail(errorMessage(e));
    });
    return () => {
      cancelled = true;
      if (openTimer !== undefined) { window.clearTimeout(openTimer); openTimer = undefined; }
      noticeAnswer.current?.(false);
      void unlisten?.then((f) => f()); void unlistenStop?.then((f) => f());
      if (torrent) void api.torrentClose(torrentLimits(getPrefs(), batterySaver()), activeStepId).catch(() => {});
    };
  }, [candidatesReady, activeCandidate, attempt, metaId, videoId]);

  return {
    state, attempt, resume: saved ?? undefined, savedProgress, kind: (candidates?.[attempt] ?? {}) as SourceKind, match: matchRef, halted: () => halted.current,
    answerNotice: (play: boolean) => { if (play) setPrefs({ torrentNotice: false }); noticeAnswer.current?.(play); },
    retry: () => {
      halted.current = false;
      failedTailRef.current = false;
      pickedFrom.current = null;
      none.current = undefined;
      setPartialReady(false);
      if (partialTimer.current !== undefined) { window.clearTimeout(partialTimer.current); partialTimer.current = undefined; }
      if (picked && titled) {
        skippedPickedRef.current = picked;
        setSkipPicked(true);
      }
      setAttempt(0);
      setCandidates(null);
      setState({ status: "searching" });
      if (titled) {
        log("Asking your add-ons again", "info", "sources");
        void refreshStreams(qc, type, videoId);
      } else {
        log("Retrying source", "info", "sources");
      }
    },
    next: () => {
      const list = candidatesRef.current;
      const current = list?.[attempt];
      if (current) clearBingeGroup(metaId, current.stream.behaviorHints?.bingeGroup);
      if (halted.current || !list || attempt + 1 >= list.length) {
        if (!halted.current && pickedFrom.current?.fromPartial) failedTailRef.current = true;
        return false;
      }
      setAttempt((a) => a + 1);
      return true;
    },
  };
}
