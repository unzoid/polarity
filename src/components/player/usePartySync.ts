import { useEffect, useRef, useState } from "react";
import {
  expectedPosition, getParty, partyAct, reportPosition, setPartyAway, setPartyBuffering, setPartyWaiting,
  useParty, type PartyMedia, type StreamHint,
} from "../../lib/party";
import type { MediaLike } from "./mpvMedia";
import { createPartyFollower, FOLLOW_MS, FRAME_STEP_EVENT, stallShownAfter } from "./partyFollower";

const REPORT_MS = 5000;

export function usePartySync({
  media, current, started, buffering, hint, leaving, asleep = false,
}: {
  media: MediaLike | null;
  current: PartyMedia;
  started: boolean;
  buffering: boolean;
  hint?: StreamHint;
  leaving: boolean;
  asleep?: boolean;
}) {
  const party = useParty();
  const inParty = !!party;
  const { videoId, label } = current;
  const startedRef = useRef(started);
  startedRef.current = started;
  const bufferingRef = useRef(buffering);
  bufferingRef.current = buffering;

  const [onOwn, setOnOwn] = useState(false);
  useEffect(() => {
    const p = getParty()?.playback;
    if (p && p.media.videoId !== videoId && !partyAct({ media: current, position: 0, paused: false })) setOnOwn(true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const pb = party?.playback;
  const roomMedia = pb?.media.videoId === videoId ? pb.media : undefined;
  useEffect(() => {
    if (!roomMedia || leaving) return;
    if ((hint && !roomMedia.hint) || (label && !roomMedia.label))
      partyAct({ media: { ...roomMedia, hint: roomMedia.hint ?? hint, label: roomMedia.label ?? label } });
  }, [roomMedia, hint, label, leaving]);

  const onRoomVideo = !!roomMedia;
  const own = onOwn && !onRoomVideo;
  useEffect(() => {
    if (inParty && !leaving && !own) setPartyWaiting(!onRoomVideo || !started);
  }, [inParty, onRoomVideo, started, leaving, own]);

  const stalled = useRef(false);
  const startedAt = useRef(-Infinity);
  useEffect(() => {
    if (!media) return;
    const mark = () => (startedAt.current = performance.now());
    media.addEventListener("play", mark);
    media.addEventListener("seeking", mark);
    return () => { media.removeEventListener("play", mark); media.removeEventListener("seeking", mark); };
  }, [media]);

  useEffect(() => {
    if (!inParty || leaving) return;
    const tell = (on: boolean) => {
      if (stalled.current !== on && media && onRoomVideo) reportPosition(videoId, media.currentTime, media.paused || on, on);
      stalled.current = on;
      setPartyBuffering(on);
    };
    if (!buffering || !started) return tell(false);
    const t = window.setTimeout(() => tell(!media?.paused), stallShownAfter(performance.now() - startedAt.current));
    return () => window.clearTimeout(t);
  }, [inParty, buffering, started, leaving, media, onRoomVideo, videoId]);

  const away = leaving || own || asleep;
  useEffect(() => {
    if (!inParty) return;
    setPartyAway(away);
    return () => { setPartyAway(true); };
  }, [inParty, away]);

  const follower = useRef<ReturnType<typeof createPartyFollower> | null>(null);
  useEffect(() => {
    if (!media || !inParty || leaving || asleep) return;
    const f = createPartyFollower({
      media, videoId, room: () => getParty()?.playback ?? null, act: partyAct, expected: expectedPosition,
      now: () => performance.now(), started: () => startedRef.current, buffering: () => bufferingRef.current,
    });
    follower.current = f;
    f.tick();
    const t = window.setInterval(f.tick, FOLLOW_MS);
    const evs: [string, EventListener][] = [["play", f.onPlayPause], ["pause", f.onPlayPause], ["seeking", f.onSeeking], [FRAME_STEP_EVENT, f.onStep]];
    evs.forEach(([ev, fn]) => media.addEventListener(ev, fn));
    return () => {
      f.stop();
      follower.current = null;
      window.clearInterval(t);
      evs.forEach(([ev, fn]) => media.removeEventListener(ev, fn));
    };
  }, [media, inParty, videoId, leaving, asleep]);

  useEffect(() => {
    if (!media || !inParty || leaving || asleep || !onRoomVideo || !started) return;
    const report = () => reportPosition(videoId, media.currentTime, media.paused || stalled.current, stalled.current);
    report();
    const t = window.setInterval(report, REPORT_MS);
    return () => window.clearInterval(t);
  }, [media, inParty, leaving, asleep, onRoomVideo, started, videoId]);

  const resync = party?.resync ?? 0;
  useEffect(() => { if (resync) follower.current?.jump(); }, [resync]);
  useEffect(() => follower.current?.tick(), [pb?.v, pb?.by]);
  useEffect(() => {
    if (started) follower.current?.tick();
    else follower.current?.restart();
  }, [started]);
}
