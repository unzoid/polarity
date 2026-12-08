import { useEffect, useRef } from "react";
import { api } from "../api";
import { useAccount } from "../account/AccountProvider";
import { useDownloads, type Download } from "../library/downloads";
import { cachedLookup, queryClient } from "../net/queries";
import { notePermission, onNoteClick, planNotes, showNote, systemPlansNotes } from "../platform/notifications";
import { usePref } from "../settings/prefs";
import { type TabRoute, useNavigation } from "../router";
import { runCheck, type CheckDeps } from "./check";
import { downloadNotes } from "./messages";
import { payloadRoute, routePayload } from "./store";

export const CHECK_EVERY = 3 * 60 * 60_000;
const FIRST_CHECK = 15_000;
const TABS = new Set(["home", "discover", "anime", "library", "calendar", "search", "settings"]);

async function show(note: Parameters<typeof showNote>[0]) {
  if ((await notePermission()) === "granted") await showNote(note);
}

export function useNotifications() {
  const { profile } = useAccount();
  const profileId = profile?.id ?? "guest";
  const notifyEpisodes = usePref("notifyEpisodes");
  const notifySeasons = usePref("notifySeasons");
  const notifyDownloads = usePref("notifyDownloads");
  const notifyScope = usePref("notifyScope");
  const notifyPacing = usePref("notifyPacing");
  const { navigate, tab } = useNavigation();

  useEffect(
    () =>
      onNoteClick((payload) => {
        const route = payloadRoute(payload);
        if (!route) return;
        if (TABS.has(route.name)) tab(route as TabRoute);
        else navigate(route);
      }),
    [navigate, tab],
  );

  useEffect(() => {
    const options = { episodes: notifyEpisodes, seasons: notifySeasons, scope: notifyScope, pacing: notifyPacing };
    let timer: ReturnType<typeof setTimeout> | undefined;
    let last = 0, stopped = false;
    const isCancelled = () => stopped;
    const deps: CheckDeps = {
      library: api.library,
      started: async () => [...(await api.continueWatching()), ...(await api.watchHistory())],
      meta: cachedLookup(queryClient).meta,
      show,
      plan: systemPlansNotes ? planNotes : null,
      isCancelled,
    };
    if (!options.episodes && !options.seasons) {
      void runCheck(profileId, options, deps, Date.now(), isCancelled).catch(() => undefined);
      return () => { stopped = true; };
    }
    const check = async () => {
      clearTimeout(timer);
      last = Date.now();
      const due = await runCheck(profileId, options, deps, Date.now(), isCancelled).catch(() => undefined);
      if (stopped) return;
      timer = setTimeout(check, due ? Math.min(CHECK_EVERY, Math.max(60_000, due - Date.now() + 1000)) : CHECK_EVERY);
    };
    const back = () => document.visibilityState === "visible" && Date.now() - last > CHECK_EVERY && void check();
    timer = setTimeout(check, FIRST_CHECK);
    document.addEventListener("visibilitychange", back);
    return () => { stopped = true; clearTimeout(timer); document.removeEventListener("visibilitychange", back); };
  }, [profileId, notifyEpisodes, notifySeasons, notifyScope, notifyPacing]);

  const { data: downloads } = useDownloads();
  const seen = useRef<Download[] | undefined>(undefined);
  useEffect(() => {
    if (!downloads) return;
    const before = seen.current;
    seen.current = downloads;
    if (!before || !notifyDownloads) return;
    for (const n of downloadNotes(before, downloads)) void show({ id: n.id, title: n.title, body: n.body, payload: routePayload(n.route) }).catch(() => undefined);
  }, [downloads, notifyDownloads]);
}
