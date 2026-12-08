import { useQuery } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "../../lib/api";
import { warnFailed } from "../../lib/errors";
import { keys } from "../../lib/net";
import { hashed, ISO3, langMatches, languageName, matchTrack, recallTracks, rememberTracks, type TrackTraits } from "../../lib/playback";
import { setPrefs, usePrefs } from "../../lib/settings";
import type { ContentType, SubtitleOption, VideoFile } from "../../lib/types";
import { isMpv, type MediaLike, type MpvMedia, type MpvTrack } from "./mpvMedia";
import { isAddonTrack, mpvSelection, OFF, type AddonSubtitle } from "./trackChoice";
import { bestAudio, bestSubtitle, forcedSubtitle, kindTags, type KindSource } from "./trackKinds";

export interface TrackOption { id: string; label: string; detail?: string; }
export { languageName };
export interface TrackPrefs { audio: string; subtitle: string; subtitleMode?: "always" | "foreign"; }

interface AudioTrackLike { id: string; label: string; language: string; kind: string; enabled: boolean; }
type AudioTrackListLike = ArrayLike<AudioTrackLike> & EventTarget;
type AddonSub = SubtitleOption & AddonSubtitle;

const ADD_WAIT_MS = 8000;
const norm = (code?: string) => (code ? (ISO3[code.toLowerCase()] ?? code) : "");
const audioTracksOf = (video: HTMLVideoElement | null) => (video as unknown as { audioTracks?: AudioTrackListLike } | null)?.audioTracks;

export function useTracks(
  media: MediaLike | null, type: ContentType, videoId: string, prefs: TrackPrefs,
  onPrefChange: (patch: { audioLanguage?: string; subtitleLanguage?: string }) => void,
  file: VideoFile = {}, online = true, memoryKey?: string,
) {
  const video = media instanceof HTMLVideoElement ? media : null;
  const mpv = isMpv(media) ? media : null;
  const { preferSdh, secondSubtitles, secondSubtitleLanguage } = usePrefs();
  const [mpvLoaded, setMpvLoaded] = useState(false);
  const [audio, setAudio] = useState<TrackOption[]>([]), [audioId, setAudioId] = useState<string>();
  const [embedded, setEmbedded] = useState<TrackOption[]>([]), [subId, setSubId] = useState<string>(OFF), [secondId, setSecondId] = useState<string>(OFF);
  const subIdRef = useRef(subId); subIdRef.current = subId;
  const secondIdRef = useRef(secondId); secondIdRef.current = secondId;
  const userChose = useRef(false), audioChose = useRef(false), secondChose = useRef(false);
  const appliedAudio = useRef(false), appliedSub = useRef(false), appliedSecond = useRef(false);
  const mountedRef = useRef(true);
  const mediaRef = useRef(media); mediaRef.current = media;
  const prevMediaRef = useRef(media);
  const subSeqRef = useRef(0);
  const secondSeqRef = useRef(0);
  const secondAbortRef = useRef<AbortController | null>(null);
  const onPrefRef = useRef(onPrefChange); onPrefRef.current = onPrefChange;
  const recalled = useMemo(() => recallTracks(memoryKey), [memoryKey]);
  const memoryRef = useRef({ memoryKey, videoId }); memoryRef.current = { memoryKey, videoId };
  const keep = useCallback((patch: Parameters<typeof rememberTracks>[2]) => rememberTracks(memoryRef.current.memoryKey, memoryRef.current.videoId, patch), []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      subSeqRef.current++;
      secondSeqRef.current++;
      secondAbortRef.current?.abort();
      secondAbortRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (prevMediaRef.current === media) return;
    prevMediaRef.current = media;
    subSeqRef.current++;
    secondSeqRef.current++;
    secondAbortRef.current?.abort();
    secondAbortRef.current = null;
    userChose.current = false;
    audioChose.current = false;
    secondChose.current = false;
    appliedAudio.current = false;
    appliedSub.current = false;
    appliedSecond.current = false;
    setMpvLoaded(false);
    setAudio([]);
    setAudioId(undefined);
    setEmbedded([]);
    setSubId(OFF);
    setSecondId(OFF);
  }, [media]);

  const external = useQuery({
    queryKey: keys.subtitles(type, videoId, file),
    queryFn: () => api.subtitles(type, videoId, file),
    staleTime: 30 * 60_000,
    enabled: online,
    placeholderData: (previous, query) => (query?.queryKey[2] === videoId ? previous : undefined),
  });

  const addonSubs = useMemo(() => {
    const seen = new Set<string>(), list: AddonSub[] = [];
    for (const s of external.data ?? []) {
      const key = `ext:${subtitleId(s)}`;
      if (seen.has(s.url) || seen.has(key)) continue;
      seen.add(s.url).add(key);
      list.push({ ...s, key });
    }
    const name = (s: AddonSub) => languageName(s.lang) ?? (s.lang || "~");
    return list.sort((a, b) => name(a).localeCompare(name(b)));
  }, [external.data]);
  const addonSubsRef = useRef(addonSubs); addonSubsRef.current = addonSubs;

  useEffect(() => {
    if (!mpv) return;
    const read = () => {
      setAudio(mpv.tracks.filter((t) => t.type === "audio").map((t) => ({ id: String(t.id), label: mpvLabel(t) })));
      setEmbedded(mpv.tracks.filter((t) => t.type === "sub" && !isAddonTrack(t)).map((t) => ({ id: `emb:${t.id}`, label: mpvLabel(t), detail: t.external ? "From a file" : undefined })));
      const now = mpvSelection(mpv.tracks, mpv.aid, mpv.sid, addonSubsRef.current);
      setAudioId(now.audioId);
      if (now.subId) setSubId(now.subId);
      if (now.secondId) setSecondId(now.secondId);
    };
    const onLoaded = () => setMpvLoaded(true);
    read();
    if (mpv.readyState >= 1) setMpvLoaded(true);
    mpv.addEventListener("tracks", read);
    mpv.addEventListener("loadedmetadata", onLoaded);
    return () => { mpv.removeEventListener("tracks", read); mpv.removeEventListener("loadedmetadata", onLoaded); };
  }, [mpv, addonSubs]);

  useEffect(() => {
    if (!video) return;
    const read = () => {
      const list = audioTracksOf(video);
      if (list) {
        const items = Array.from(list);
        setAudio(items.map((t, i) => ({ id: t.id || String(i), label: t.label || languageName(t.language) || `Track ${i + 1}` })));
        const on = items.findIndex((t) => t.enabled);
        if (on >= 0) setAudioId(items[on].id || String(on));
      }
      setEmbedded(Array.from(video.textTracks).filter((t) => !t.id.startsWith("ext:")).map((t, i) => ({ id: `emb:${i}`, label: t.label || languageName(t.language) || `Subtitle ${i + 1}` })));
    };
    read();
    const audioList = audioTracksOf(video);
    video.addEventListener("loadedmetadata", read); video.textTracks.addEventListener("addtrack", read);
    audioList?.addEventListener("addtrack", read); audioList?.addEventListener("change", read);
    return () => {
      video.removeEventListener("loadedmetadata", read); video.textTracks.removeEventListener("addtrack", read);
      audioList?.removeEventListener("addtrack", read); audioList?.removeEventListener("change", read);
    };
  }, [video]);

  const audioCandidates = useCallback((): (TrackTraits & KindSource & { id: string })[] =>
    mpv ? mpv.tracks.filter((t) => t.type === "audio").map(mpvCandidate)
      : Array.from((audioTracksOf(video) ?? []) as ArrayLike<AudioTrackLike>).map((t, i) => ({ ...htmlTraits(t.id || String(i), t.language, t.label), kind: t.kind })),
  [mpv, video]);

  const subtitleCandidates = useCallback((): (TrackTraits & KindSource & { id: string })[] =>
    mpv ? mpv.tracks.filter((t) => t.type === "sub" && !isAddonTrack(t)).map(mpvCandidate)
      : video ? Array.from(video.textTracks).filter((t) => !t.id.startsWith("ext:")).map((t, i) => ({ ...htmlTraits(String(i), t.language, t.label), kind: t.kind })) : [],
  [mpv, video]);

  const selectAudio = useCallback((id: string, remember = true) => {
    if (remember) audioChose.current = true;
    if (mpv) {
      if (id === "default") return;
      audioChose.current = true;
      void mpv.set("aid", Number(id));
      const track = mpv.tracks.find((t) => t.id === Number(id) && t.type === "audio");
      if (track && remember) { if (track.lang) onPrefRef.current({ audioLanguage: norm(track.lang) }); keep({ audio: mpvTraits(track) }); }
      return setAudioId(id);
    }
    const list = audioTracksOf(video);
    if (!list) return;
    Array.from(list).forEach((t, i) => {
      const tid = t.id || String(i);
      t.enabled = tid === id;
      if (tid === id && remember) { if (t.language) onPrefRef.current({ audioLanguage: norm(t.language) }); keep({ audio: htmlTraits(tid, t.language, t.label) }); }
    });
    setAudioId(id);
  }, [video, mpv, keep]);

  const rememberAddon = useCallback((id: string) => {
    const sub = addonSubs.find((x) => x.key === id);
    if (sub) keep({ subtitle: { addon: { lang: sub.lang, id: subtitleId(sub) } } });
  }, [addonSubs, keep]);

  const selectSubtitle = useCallback(async (id: string, remember = true) => {
    const seq = ++subSeqRef.current;
    const isStale = () => !mountedRef.current || subSeqRef.current !== seq || mediaRef.current !== media;
    if (remember) {
      userChose.current = true;
      appliedSub.current = true;
    }
    if (mpv) {
      setSubId(id);
      let ok = true;
      if (id === OFF) void mpv.set("sid", "no");
      else if (id.startsWith("emb:")) void mpv.set("sid", Number(id.slice(4)));
      else {
        const sub = addonSubs.find((x) => x.key === id);
        if (!sub) return;
        const loaded = mpv.tracks.find((t) => t.type === "sub" && t["external-filename"] === sub.url);
        if (loaded) void mpv.set("sid", loaded.id);
        else {
          ok = await mpv.command("sub-add", sub.url, "select", languageName(sub.lang) ?? sub.lang, ISO3[sub.lang] ?? sub.lang)
            .then(() => true, (e: unknown) => (warnFailed("Adding the subtitle")(e), false));
          if (isStale()) return;
        }
      }
      if (!ok) {
        const now = mpvSelection(mpv.tracks, mpv.aid, mpv.sid, addonSubsRef.current);
        setSubId(now.subId ?? OFF);
        return;
      }
      if (remember) {
        const track = id.startsWith("emb:") ? mpv.tracks.find((t) => t.type === "sub" && t.id === Number(id.slice(4))) : undefined;
        onPrefRef.current({ subtitleLanguage: id === OFF ? "" : norm(track?.lang ?? addonSubs.find((x) => x.key === id)?.lang) });
        if (id === OFF) keep({ subtitle: { off: true } });
        else if (track) keep({ subtitle: { embedded: mpvTraits(track) } });
        else if (!id.startsWith("emb:")) rememberAddon(id);
      }
      return;
    }
    if (!video) return;
    const prevSubId = subIdRef.current;
    setSubId(id);
    const list = Array.from(video.textTracks);
    let target: TextTrack | undefined;
    if (id.startsWith("ext:")) {
      target = list.find((t) => t.id === id);
      if (!target) {
        const sub = addonSubs.find((s) => s.key === id);
        if (!sub) return;
        let vtt: string;
        try {
          vtt = await api.subtitleVtt(sub.url);
        } catch (e) {
          warnFailed("Loading the subtitle")(e);
          if (!isStale()) setSubId(prevSubId);
          return;
        }
        if (isStale()) return;
        const blobUrl = URL.createObjectURL(new Blob([vtt], { type: "text/vtt" }));
        if (isStale()) {
          URL.revokeObjectURL(blobUrl);
          return;
        }
        const el = Object.assign(document.createElement("track"), {
          kind: "subtitles", id, label: languageName(sub.lang) ?? sub.lang, srclang: ISO3[sub.lang] ?? sub.lang,
          src: blobUrl,
        });
        video.appendChild(el);
        target = el.track;
      }
    } else if (id.startsWith("emb:")) target = list.filter((t) => !t.id.startsWith("ext:"))[Number(id.slice(4))];
    if (isStale()) return;
    for (const t of Array.from(video.textTracks)) t.mode = t === target ? "showing" : "disabled";
    if (remember) {
      onPrefRef.current({ subtitleLanguage: id === OFF ? "" : norm(target?.language || addonSubs.find((s) => s.key === id)?.lang) });
      if (id === OFF) keep({ subtitle: { off: true } });
      else if (id.startsWith("emb:") && target) keep({ subtitle: { embedded: htmlTraits(id.slice(4), target.language, target.label) } });
      else if (id.startsWith("ext:")) rememberAddon(id);
    }
  }, [media, video, mpv, addonSubs, keep, rememberAddon]);

  const selectSecond = useCallback(async (id: string, remember = true) => {
    if (!mpv) return;
    const seq = ++secondSeqRef.current;
    secondAbortRef.current?.abort();
    const ac = new AbortController();
    secondAbortRef.current = ac;
    const isStale = () => !mountedRef.current || secondSeqRef.current !== seq || mediaRef.current !== media;
    if (remember) secondChose.current = true;
    const prevSecondId = secondIdRef.current;
    setSecondId(id);
    let lang = "";
    if (id === OFF) void mpv.set("secondary-sid", "no");
    else if (id.startsWith("emb:")) {
      lang = norm(mpv.tracks.find((t) => t.type === "sub" && t.id === Number(id.slice(4)))?.lang);
      void mpv.set("secondary-sid", Number(id.slice(4)));
    } else {
      const sub = addonSubs.find((x) => x.key === id);
      if (!sub) return;
      lang = norm(sub.lang);
      let track = mpv.tracks.find((t) => t.type === "sub" && t["external-filename"] === sub.url);
      if (!track) {
        const added = await mpv.command("sub-add", sub.url, "auto", languageName(sub.lang) ?? sub.lang, ISO3[sub.lang] ?? sub.lang)
          .then(() => true, (e: unknown) => (warnFailed("Adding the second subtitle")(e), false));
        if (isStale()) return;
        track = added ? await addedTrack(mpv, sub.url, ac.signal) : undefined;
        if (isStale()) return;
      }
      if (track) void mpv.set("secondary-sid", track.id);
      else {
        setSecondId(prevSecondId);
        return;
      }
    }
    if (remember && !isStale()) setPrefs({ secondSubtitleLanguage: lang });
  }, [media, mpv, addonSubs]);

  useEffect(() => {
    if (appliedAudio.current || audioChose.current || !(recalled?.audio || prefs.audio) || !(video || (mpv && mpvLoaded))) return;
    const list = audioCandidates();
    if (!list.length) return;
    appliedAudio.current = true;
    const match = (recalled?.audio && matchTrack(recalled.audio, list)) || (prefs.audio ? bestAudio(list.filter((t) => langMatches(t.lang, prefs.audio))) : undefined);
    if (match && match.id !== audioId) selectAudio(match.id, false);
  }, [recalled, prefs.audio, video, mpv, mpvLoaded, audio, audioId, selectAudio, audioCandidates]);

  useEffect(() => {
    if (appliedSub.current || !(video || (mpv && mpvLoaded))) return;
    if (userChose.current) { appliedSub.current = true; return; }
    const want = recalled?.subtitle;
    if (!want && !prefs.subtitle) { appliedSub.current = true; return; }
    if (want && "off" in want) { appliedSub.current = true; void selectSubtitle(OFF, false); return; }
    const own = subtitleCandidates();
    if (want && "embedded" in want) { const m = matchTrack(want.embedded, own); if (m) { appliedSub.current = true; void selectSubtitle(`emb:${m.id}`, false); return; } }
    if (want && "addon" in want) {
      if (external.isLoading) return;
      const ext = addonSubs.find((x) => x.key === `ext:${want.addon.id}`);
      if (ext) { appliedSub.current = true; void selectSubtitle(ext.key, false); return; }
    }
    if (!prefs.subtitle) { appliedSub.current = true; return; }
    const inLanguage = own.filter((t) => langMatches(t.lang, prefs.subtitle));
    if (prefs.subtitleMode === "foreign") {
      const audioTracks = mpv ? mpv.tracks.filter((t) => t.type === "audio").map((t) => ({ lang: t.lang, on: t === mpv.playing("audio") }))
        : Array.from((audioTracksOf(video) ?? []) as ArrayLike<AudioTrackLike>).map((t) => ({ lang: t.language, on: t.enabled }));
      const playing = (prefs.audio && audioTracks.find((t) => langMatches(t.lang, prefs.audio))?.lang) || audioTracks.find((t) => t.on)?.lang || (audioTracks.length === 1 ? audioTracks[0].lang : undefined);
      if (playing && langMatches(playing, prefs.subtitle)) {
        appliedSub.current = true;
        const forced = forcedSubtitle(inLanguage);
        if (forced) void selectSubtitle(`emb:${forced.id}`, false);
        return;
      }
    }
    const embeddedMatch = bestSubtitle(inLanguage, preferSdh);
    if (embeddedMatch) { appliedSub.current = true; void selectSubtitle(`emb:${embeddedMatch.id}`, false); return; }
    if (external.isLoading) return;
    appliedSub.current = true;
    const ext = addonSubs.find((x) => langMatches(x.lang, prefs.subtitle));
    if (ext) void selectSubtitle(ext.key, false);
  }, [recalled, prefs.subtitle, prefs.subtitleMode, prefs.audio, preferSdh, video, mpv, mpvLoaded, audio, embedded, addonSubs, external.isLoading, selectSubtitle, subtitleCandidates]);

  useEffect(() => {
    if (!mpv || !mpvLoaded || !secondSubtitles || !secondSubtitleLanguage || appliedSecond.current || secondChose.current || !appliedSub.current) return;
    const main = mpv.playing("sub");
    const match = bestSubtitle(subtitleCandidates().filter((t) => langMatches(t.lang, secondSubtitleLanguage) && t.id !== String(main?.id)), preferSdh);
    if (match) { appliedSecond.current = true; void selectSecond(`emb:${match.id}`, false); return; }
    if (external.isLoading) return;
    appliedSecond.current = true;
    const ext = addonSubs.find((x) => langMatches(x.lang, secondSubtitleLanguage) && x.url !== main?.["external-filename"]);
    if (ext) void selectSecond(ext.key, false);
  }, [mpv, mpvLoaded, secondSubtitles, secondSubtitleLanguage, preferSdh, subId, embedded, addonSubs, external.isLoading, selectSecond, subtitleCandidates]);

  useEffect(() => {
    if (!mpv || secondSubtitles) return;
    if (mpv.tracks.some((t) => t.type === "sub" && t.selected && t["main-selection"] === 1)) void mpv.set("secondary-sid", "no");
    setSecondId(OFF);
  }, [mpv, secondSubtitles]);

  useEffect(() => () => video?.querySelectorAll("track").forEach((t) => { if (t.src.startsWith("blob:")) URL.revokeObjectURL(t.src); t.remove(); }), [video]);

  return {
    audio, audioId, selectAudio,
    subtitles: [{ id: OFF, label: "Off" }, ...embedded, ...addonOptions(addonSubs)],
    subId, selectSubtitle, secondId, selectSecond, subtitlesLoading: external.isLoading,
  };
}

function addonOptions(subs: readonly AddonSub[]): TrackOption[] {
  const total = new Map<string, number>(), seen = new Map<string, number>();
  for (const s of subs) total.set(`${s.lang}\n${s.addon}`, (total.get(`${s.lang}\n${s.addon}`) ?? 0) + 1);
  return subs.map((s) => {
    const k = `${s.lang}\n${s.addon}`, n = (seen.get(k) ?? 0) + 1;
    seen.set(k, n);
    return { id: s.key, label: languageName(s.lang) ?? (s.lang || "Unknown language"), detail: (total.get(k) ?? 1) > 1 ? `${s.addon} · ${n}` : s.addon };
  });
}

function addedTrack(mpv: MpvMedia, url: string, signal?: AbortSignal): Promise<MpvTrack | undefined> {
  const find = () => mpv.tracks.find((t) => t.type === "sub" && t["external-filename"] === url);
  return new Promise((resolve) => {
    if (signal?.aborted) return resolve(undefined);
    if (find()) return resolve(find());
    const done = (aborted = false) => {
      mpv.removeEventListener("tracks", onTracks);
      signal?.removeEventListener("abort", onAbort);
      window.clearTimeout(timer);
      resolve(aborted ? undefined : find());
    };
    const onTracks = () => { if (find()) done(false); };
    const onAbort = () => done(true);
    const timer = window.setTimeout(() => done(false), ADD_WAIT_MS);
    mpv.addEventListener("tracks", onTracks);
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

function mpvLabel(t: MpvTrack) {
  const name = t.title || languageName(t.lang) || `Track ${t.id}`, ch = t["demux-channel-count"];
  const layout = t.type === "audio" ? (ch === 6 ? "5.1" : ch === 8 ? "7.1" : ch === 2 ? "Stereo" : ch === 1 ? "Mono" : undefined) : undefined;
  const lang = t.title && t.lang ? languageName(t.lang) : undefined;
  return [name, lang && lang !== name ? lang : undefined, layout, ...kindTags(t)].filter(Boolean).join(" · ");
}

const mpvTraits = (t: MpvTrack): TrackTraits & { id: string } => ({ id: String(t.id), lang: t.lang, title: t.title, codec: t.codec, channels: t["demux-channel-count"] });
const mpvCandidate = (t: MpvTrack): TrackTraits & KindSource & { id: string } => ({ ...mpvTraits(t), forced: t.forced, "hearing-impaired": t["hearing-impaired"], "visual-impaired": t["visual-impaired"] });
const htmlTraits = (id: string, lang: string, label: string): TrackTraits & { id: string } => ({ id, lang: lang || undefined, title: label || undefined });
const subtitleId = (s: SubtitleOption) => hashed(`${s.addon}\n${s.id || s.url}`);
