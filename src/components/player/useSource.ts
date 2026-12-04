import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../lib/api";
import { errorMessage } from "../../lib/errors";
import { runtimeSeconds } from "../../lib/format";
import { downloadedStream, useDownloads } from "../../lib/library";
import { keys, useMeta, useProgress, useStreams } from "../../lib/net";
import { sameFile, type StreamHint } from "../../lib/party";
import { batterySaver, on, onMobileData, torrentsPlayHere } from "../../lib/platform";
import {
  airedAt, askedLine, autoPickOrder, describeStream, describeTorrent, findWrongTitles, noneFound, noSources,
  recordFail, recordTry, rememberBingeGroup, savedDownload, savedSource, torrentBlocked, torrentLimits,
  useMatchContext, useTitleSettings, wantedTitleOf, type SourceKind, type TorrentStep,
} from "../../lib/playback";
import { getPrefs, setPrefs } from "../../lib/settings";
import type { ContentType, Playable, Progress, Stream } from "../../lib/types";
import type { LogStep } from "./useStartLog";

export type SourceState =
  | { status: "searching" }
  | { status: "resolving"; stream: Stream; label?: string }
  | { status: "notice"; stream: Stream; label?: string }
  | { status: "ready"; stream: Stream; url: string; label?: string }
  | { status: "failed"; reason: string; settings?: "sources" | "addons" };

interface Candidate { stream: Stream; label?: string; addon?: string; group?: string | null; }
let torrentSteps = 0;

export function useSource(
  type: ContentType, metaId: string, videoId: string, picked: Stream | undefined,
  prefer: StreamHint | undefined, log: LogStep, started: () => boolean = () => false,
) {
  const qc = useQueryClient();
  const progress = useProgress(metaId);
  const [saved, setSaved] = useState<Progress | null | undefined>(undefined);
  useEffect(() => {
    if (saved !== undefined) return;
    if (progress.data) setSaved(progress.data.find((p) => p.videoId === videoId) ?? null);
    else if (progress.isError) setSaved(null);
  }, [progress.data, progress.isError, saved, videoId]);

  const downloads = useDownloads();
  const resumeLocal = useMemo(() => savedDownload(saved, { metaId, videoId }, downloadedStream(downloads.data, videoId)), [saved, metaId, videoId, downloads.data]);
  const needsRanking = !picked && !resumeLocal;
  const streams = useStreams(type, needsRanking ? videoId : undefined);
  const { settings } = useTitleSettings(type, videoId);
  const { data: meta } = useMeta(type, metaId, needsRanking);
  const wantedTitle = useMemo(() => wantedTitleOf(meta, videoId, saved?.name), [meta, videoId, saved?.name]);
  const match = useMatchContext(settings, runtimeSeconds(meta?.runtime), airedAt(meta, videoId), meta?.details?.originalLanguage, wantedTitle);
  const matchRef = useRef(match); matchRef.current = match;
  useEffect(() => { if (needsRanking) log("Asking your add-ons for sources", "info", "sources"); }, [needsRanking, log]);

  const [candidates, setCandidates] = useState<Candidate[] | null>(null);
  const none = useRef<{ reason: string; settings?: "sources" | "addons" } | undefined>(undefined);
  const answer = streams.isStale && streams.isFetching ? undefined : streams.data;
  useEffect(() => {
    if (candidates) return;
    if (picked) { log("Using the source you picked", "info", "sources"); return setCandidates([{ stream: picked }]); }
    if (!prefer) {
      if (saved === undefined || downloads.isPending) return;
      if (resumeLocal) { log("Resuming with this episode's download, the source it was last played from", "info", "sources"); return setCandidates([{ stream: resumeLocal }]); }
    }
    if (answer) {
      const ranked = autoPickOrder(answer.streams, settings, metaId, matchRef.current);
      const same = prefer ? answer.streams.find((r) => sameFile(r.stream, prefer)) : undefined;
      const { streams: all, failed, hidden = 0, asked, ids } = answer;
      const addons = new Set(all.map((r) => r.addon)).size, filtered = all.length - ranked.length + hidden, found = all.length + hidden;
      if (asked) log(askedLine(asked, ids ?? [videoId]), asked.length ? "info" : "warn", "sources");
      if (found || !asked) log(`Found ${found} source${found === 1 ? "" : "s"} from ${addons} add-on${addons === 1 ? "" : "s"}${filtered > 0 ? `; ${filtered} left out by your source filters` : ""}`, all.length ? "ok" : "warn", "sources");
      else if (asked.length > failed.length) log(noneFound(asked.length), "warn", "sources");
      if (failed.length) log(`No answer from: ${failed.join(", ")}`, "warn", "sources");
      none.current = noSources({ asked: asked?.length, answered: asked ? asked.length - failed.length : undefined, found, filtered });
      const others = all.filter((r) => r.otherEpisode).length;
      if (others) log(`${others} of them ${others === 1 ? "is a file" : "are files"} of another episode, left for last and not tried`, "info", "sources");
      const wrongTitles = findWrongTitles(all, matchRef.current.wantedTitle);
      if (wrongTitles.size) log(`${wrongTitles.size} of them ${wrongTitles.size === 1 ? "names" : "name"} another title, left for last and not tried`, "info", "sources");
      if (same) log("Using the watch party's file", "info", "sources");
      const resume = prefer ? undefined : savedSource(saved, { metaId, videoId }, all, wrongTitles);
      if (saved?.stream && !prefer) log(resume ? `Resuming with the source this was last played from (${videoId})` : `The source this was last played from isn't among the sources for ${videoId}: choosing again`, resume ? "info" : "warn", "sources");
      const first = same ?? resume;
      setCandidates((first ? [first, ...ranked.filter((r) => r !== first)] : ranked).slice(0, 5).map((s) => ({ stream: s.stream, label: s.label, addon: s.addon, group: s.quality.source })));
    } else if (streams.isError && !streams.isFetching) {
      log(`Couldn't ask the add-ons: ${errorMessage(streams.error)}`, "fail", "sources");
      setCandidates([]);
    }
  }, [candidates, picked, prefer, saved, resumeLocal, downloads.isPending, answer, streams.isError, streams.isFetching, streams.error, settings, metaId, videoId, log]);

  const [attempt, setAttempt] = useState(0);
  const [state, setState] = useState<SourceState>({ status: "searching" });
  const startedNow = useRef(started); startedNow.current = started;
  const noticeAnswer = useRef<((play: boolean) => void) | undefined>(undefined);
  const halted = useRef(false);

  useEffect(() => {
    if (!candidates) return;
    const candidate = candidates[attempt];
    if (!candidate) {
      const empty = none.current ?? noSources({ found: 0, filtered: 0 });
      const reason = candidates.length ? "None of the sources could be played." : empty.reason;
      if (!candidates.length) log(reason, "fail", "sources");
      return setState({ status: "failed", reason, ...(!candidates.length && empty.settings && { settings: empty.settings }) });
    }
    let cancelled = false, torrent = false;
    const name = [candidate.label, candidate.addon].filter(Boolean).join(" · ");
    log(`Source ${attempt + 1} of ${candidates.length}${name ? `: ${name}` : ""}`, "info", "link");
    const blocked = candidate.stream.infoHash ? torrentBlocked(getPrefs(), onMobileData(), torrentsPlayHere) : null;
    if (blocked) {
      if (attempt + 1 < candidates.length) {
        log(blocked.settings ? "A torrent on mobile data: passed over (Settings → Sources)" : `${blocked.reason} Passed over.`, "warn", "link");
        return setAttempt(attempt + 1);
      }
      log(blocked.reason, "fail", "link");
      return setState({ status: "failed", reason: blocked.reason, ...(blocked.settings && { settings: "sources" as const }) });
    }
    setState({ status: "resolving", ...candidate });
    recordTry(candidate);
    const fail = (reason: string) => {
      recordFail(candidate); log(reason, "fail", "link");
      if (!halted.current && attempt + 1 < candidates.length) { log("Trying the next source", "warn", "link"); setAttempt(attempt + 1); }
      else setState({ status: "failed", reason });
    };
    let unlisten: Promise<() => void> | undefined, unlistenStop: Promise<() => void> | undefined;
    const ready = (url: string) => { rememberBingeGroup(metaId, candidate.stream.behaviorHints?.bingeGroup); setState({ status: "ready", url, ...candidate }); };
    api.resolveStream(candidate.stream).then(async (p: Playable) => {
      if (cancelled) return;
      if (p.kind === "url") { log(`Link: ${describeStream(candidate.stream, p.url)}`, "info", "link"); ready(p.url); }
      else if (p.kind === "torrent") {
        if (getPrefs().torrentNotice) {
          setState({ status: "notice", ...candidate });
          const play = await new Promise<boolean>((resolve) => (noticeAnswer.current = resolve));
          noticeAnswer.current = undefined;
          if (cancelled || !play) return;
          setState({ status: "resolving", ...candidate });
        }
        log(`Link: ${describeStream(candidate.stream)}`, "info", "link");
        const stepId = ++torrentSteps;
        unlisten = on<{ id: number; step: TorrentStep }>("player://torrent", (e) => {
          if (cancelled || e.id !== stepId || (e.step.kind === "peers" && startedNow.current())) return;
          const { text, tone, stage, key } = describeTorrent(e.step);
          log(text, tone, stage, key);
        });
        unlistenStop = on("player://torrent-stopped", () => {
          if (cancelled) return;
          halted.current = true;
          const reason = "Torrent playback stopped while Polarity was in the background. Play it again to go on from where you were.";
          log(reason, "fail", "player"); setState({ status: "failed", reason });
        });
        torrent = true;
        const { url } = await api.torrentOpen(candidate.stream, torrentLimits(getPrefs(), batterySaver()), stepId);
        if (!cancelled) ready(url);
      } else fail(p.kind === "unsupported" ? p.reason : "This source opens outside the player.");
    }).catch((e) => !cancelled && fail(errorMessage(e)));
    return () => {
      cancelled = true; noticeAnswer.current?.(false);
      void unlisten?.then((f) => f()); void unlistenStop?.then((f) => f());
      if (torrent) void api.torrentClose(torrentLimits(getPrefs(), batterySaver())).catch(() => {});
    };
  }, [candidates, attempt, log, metaId]);

  return {
    state, resume: saved ?? undefined, kind: (candidates?.[attempt] ?? {}) as SourceKind, match: matchRef, halted: () => halted.current,
    answerNotice: (play: boolean) => { if (play) setPrefs({ torrentNotice: false }); noticeAnswer.current?.(play); },
    retry: () => {
      halted.current = false; setState({ status: "searching" }); log("Asking your add-ons again", "info", "sources");
      void qc.invalidateQueries({ queryKey: keys.streams(type, videoId), refetchType: "all" }).then(() => { none.current = undefined; setAttempt(0); setCandidates(null); });
    },
    next: () => { if (halted.current || !candidates || attempt + 1 >= candidates.length) return false; setAttempt((a) => a + 1); return true; },
  };
}
