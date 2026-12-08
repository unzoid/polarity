import { useMutation, useQueryClient } from "@tanstack/react-query";
import { memo, useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { ChevronLeft, ChevronRight } from "../components/icons";
import { limitLabel, SET_IN_PROFILE } from "../components/profileLock/LimitFromProfile";
import { ANIME_SHELVES, setShelfVisible, useShelfVisible, type AnimeShelfId } from "../lib/anime";
import { api } from "../lib/api";
import { useLimitFromProfile, useViewingLimit } from "../lib/catalog";
import { errorMessage } from "../lib/errors";
import { useT } from "../lib/i18n";
import { keys, useAddons } from "../lib/net";
import { os, torrentsPlayHere } from "../lib/platform";
import { usePref } from "../lib/settings";
import { choicesOf, numberLabel, shownNumber, storedNumber, tvNumberSteps, useSetting } from "../lib/settings/catalog";
import { createStore, type Store } from "../lib/store";
import { useBack, usePageActive } from "./shell";
import { playSound } from "./sounds";
import { focusWhenReady } from "./spatial";
import { TvKeyboard } from "./TvKeyboard";

type Choice<T> = { value: T; label: string };
type CategoryId = "playback" | "sources" | "addons" | "browsing" | "anime" | "tv";

const CATEGORY_KEYS = [
  { id: "playback" as const, titleKey: "settings.section.playback" as const, captionKey: "settings.tv.cat.playbackCaption" as const },
  { id: "sources" as const, titleKey: "settings.section.sources" as const, captionKey: "settings.tv.cat.sourcesCaption" as const },
  { id: "addons" as const, titleKey: "settings.section.addons" as const, captionKey: "settings.tv.cat.addonsCaption" as const },
  { id: "browsing" as const, titleKey: "settings.section.browsing" as const, captionKey: "settings.tv.cat.browsingCaption" as const },
  { id: "anime" as const, titleKey: "settings.section.anime" as const, captionKey: "settings.tv.cat.animeCaption" as const },
  { id: "tv" as const, titleKey: "settings.tv.cat.tvTitle" as const, captionKey: "settings.tv.cat.tvCaption" as const },
] as const;

const ANIME_SHELF_LABEL_KEYS = {
  hero: "browse.featured",
  today: "anime.airingToday",
  season: "anime.thisSeason",
  trending: "settings.anime.shelf.trendingNow",
  upcoming: "settings.anime.shelf.nextSeason",
  top: "settings.anime.shelf.highestRated",
  popular: "settings.anime.shelf.mostPopular",
  movies: "nav.movies",
  genres: "browse.genres",
} as const satisfies Record<AnimeShelfId, string>;

const ROWS: Record<Exclude<CategoryId, "anime" | "addons">, string[]> = {
  playback: ["autoplayNext", "autoplayCountdown", "stillWatchingAfter", "autoSkip", "autoSkipDelay", "cropMode", "resumePlayback", "seekStep", "pauseShowsControls", "pauseDetails", "showPlayingFormat", "audioLanguage", "subtitleLanguage", "preferSdh", "maxVolume", ...(os === "ios" ? [] : ["passthrough"])],
  sources: ["autoPickSource", "maxResolution", "preferScreenResolution", "hideCam", "sourceSort", "sourceFiltersHide", ...(torrentsPlayHere ? ["torrentUploadMbps", "torrentCacheGb", "torrentKeepSharing"] : []), ...(os === "android" ? ["torrentMobileData"] : [])],
  browsing: ["displayLanguage", "trailerAutoplay", "trailerSound", "showCardRatings", "cardRatingPosition", "viewingLimit", "viewingHideUnrated", "matureContent", "showCalendar", "showContinueWatching", "hideWatched"],
  tv: ["uiSounds", "uiSoundPack", "uiSoundVolume", "padLabels", "padHints", "padStick", "padStickSensitivity", "padRepeat", "controllerAlerts"],
};
const ANIME_ROWS = ["animeTitles", "animeAudioLanguage", "animeSubtitleLanguage", "animeCardScores", "animeScoreFormat", "animeCardCountdown", "animeSeparateEntries"];

export function TvSettings({ page }: { page?: string }) {
  const t = useT();
  const active = usePageActive();
  const categories = useMemo(
    () => CATEGORY_KEYS.map((c) => ({ id: c.id, title: t(c.titleKey), caption: t(c.captionKey) })),
    [t],
  );
  const asked = categories.find((c) => c.id === page)?.id ?? null;
  const [open, setOpen] = useState<CategoryId | null>(asked);
  const focusedRef = useRef<CategoryId>(asked ?? "playback");
  const helpStore = useRef<Store<string | undefined>>(undefined);
  if (!helpStore.current) {
    helpStore.current = createStore<string | undefined>(categories.find((c) => c.id === (asked ?? "playback"))?.caption);
  }
  const setHelp = useCallback((text: string | undefined) => helpStore.current!.set(text), []);
  const listRef = useRef<HTMLDivElement>(null);
  const cancelFocus = useRef<(() => void) | undefined>(undefined);
  useEffect(() => () => cancelFocus.current?.(), []);

  const go = useCallback(
    (next: CategoryId | null) => {
      setOpen(next);
      const id = next ?? focusedRef.current;
      helpStore.current!.set(categories.find((c) => c.id === id)?.caption);
      // The row you pressed is gone: land in the new list once it's in.
      cancelFocus.current?.();
      const raf = requestAnimationFrame(() => {
        cancelFocus.current = focusWhenReady(listRef.current);
      });
      cancelFocus.current = () => cancelAnimationFrame(raf);
    },
    [categories],
  );
  useBack(active && !!open, () => go(null));
  const category = open ? categories.find((c) => c.id === open)! : null;

  return (
    <div className="tv-settings">
      <div className="tv-settings-list" ref={listRef} key={open ?? "root"} data-nav-scroll>
        {category ? (
          <><p className="tv-settings-eyebrow">{t("settings.title")}</p><h1 className="tv-heading">{category.title}</h1><CategoryRows id={category.id} active={active} onHelp={setHelp} /></>
        ) : (
          <>
            <h1 className="tv-heading">{t("settings.title")}</h1>
            {categories.map((c) => (
              <button
                key={c.id}
                className="tv-settings-row"
                data-nav-default={c.id === focusedRef.current || undefined}
                onFocus={() => {
                  focusedRef.current = c.id;
                  setHelp(c.caption);
                }}
                onClick={() => go(c.id)}
              >
                <span className="tv-settings-label">{c.title}</span>
                <ChevronRight size={18} className="tv-settings-chevron" />
              </button>
            ))}
          </>
        )}
      </div>
      <SettingsHelpBar store={helpStore.current} />
    </div>
  );
}

/** Isolated leaf bar: focus moves across settings rows update only this paragraph, never the settings tree. */
function SettingsHelpBar({ store }: { store: Store<string | undefined> }) {
  const help = store.use();
  if (!help) return null;
  return (
    <p className="tv-settings-help" role="status" aria-live="polite">
      {help}
    </p>
  );
}

const CategoryRows = memo(function CategoryRows({ id, active, onHelp }: { id: CategoryId; active: boolean; onHelp: (text: string | undefined) => void }) {
  const t = useT();
  const animeEnabled = usePref("animeEnabled");
  const shelfVisible = useShelfVisible();
  const onOff = useMemo<Choice<boolean>[]>(() => [{ value: false, label: t("common.off") }, { value: true, label: t("common.on") }], [t]);
  if (id === "addons") return <TvAddonsRows active={active} onHelp={onHelp} />;
  if (id !== "anime") return ROWS[id].map((setting, i) => <SettingRow key={setting} id={setting} first={i === 0} onHelp={onHelp} />);
  return (
    <>
      <SettingRow id="animeEnabled" first onHelp={onHelp} />
      {animeEnabled && (
        <>
          {ANIME_ROWS.map((setting) => <SettingRow key={setting} id={setting} onHelp={onHelp} />)}
          {ANIME_SHELVES.filter((s) => s.id !== "hero").map((s) => {
            const shelfLabel = t(ANIME_SHELF_LABEL_KEYS[s.id]);
            return (
              <Row key={s.id} label={shelfLabel} choices={onOff} isToggle value={shelfVisible(s.id)} onChange={(v) => setShelfVisible(s.id, v)} onFocus={() => onHelp(t("settings.tv.animeShelfHelp", { shelf: shelfLabel }))} />
            );
          })}
        </>
      )}
    </>
  );
});

function TvAddonsRows({ active, onHelp }: { active: boolean; onHelp: (text: string | undefined) => void }) {
  const t = useT();
  const qc = useQueryClient();
  const { data: addons = [] } = useAddons();
  const [adding, setAdding] = useState(false);
  const [url, setUrl] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [armedRemove, setArmedRemove] = useState<string | null>(null);
  const onOff = useMemo<Choice<boolean>[]>(() => [{ value: false, label: t("common.off") }, { value: true, label: t("common.on") }], [t]);
  const refresh = () => Promise.all([keys.addons, keys.streamsAll, ["subtitles"], keys.addonCatalogAll].map((queryKey) => qc.invalidateQueries({ queryKey })));
  const onError = (e: unknown) => setError(errorMessage(e));
  const install = useMutation({ mutationFn: api.installAddon, onSuccess: () => { setUrl(""); setAdding(false); setError(null); void refresh(); }, onError });
  const toggle = useMutation({ mutationFn: ({ id, on }: { id: string; on: boolean }) => api.setAddonEnabled(id, on), onSuccess: () => void refresh(), onError });
  const remove = useMutation({ mutationFn: api.removeAddon, onSuccess: () => { setArmedRemove(null); void refresh(); }, onError });
  const submit = () => { const trimmed = url.trim(); if (trimmed && !install.isPending) { setError(null); install.mutate(trimmed); } };

  return (
    <>
      <button className="tv-settings-row" data-nav-default={addons.length === 0 || undefined} onFocus={() => onHelp(t("settings.tv.addons.urlHelp"))} onClick={() => { setAdding((a) => !a); setError(null); }}>
        <span className="tv-settings-label">{adding ? t("settings.tv.addons.hideKeyboard") : t("settings.tv.addons.installByUrl")}</span><ChevronRight size={18} className="tv-settings-chevron" />
      </button>
      {adding && (
        <div className="tv-osk tv-addons-install">
          <TvKeyboard text={url} onChange={setUrl} onSubmit={submit} placeholder="https://addon.example.com/manifest.json" active={active} max={300} url />
          <button className="tv-settings-row" disabled={!url.trim() || install.isPending} onClick={submit} onFocus={() => onHelp(t("settings.tv.addons.installHelp"))}>
            <span className="tv-settings-label">{install.isPending ? t("settings.addons.installing") : t("settings.tv.addons.installBtn")}</span>
          </button>
        </div>
      )}
      {error && <p className="tv-settings-error" role="alert">{error}</p>}
      {addons.length === 0 ? (
        <p className="tv-settings-empty">{t("settings.tv.addons.empty")}</p>
      ) : (
        addons.map((a, i) => {
          const armed = armedRemove === a.manifest.id;
          return (
            <div key={a.manifest.id} className="tv-addon-group">
              <Row label={a.manifest.name} choices={onOff} isToggle value={!a.disabled} first={i === 0} onChange={(on) => toggle.mutate({ id: a.manifest.id, on })} onFocus={() => onHelp(a.manifest.description ? t("settings.tv.addons.versionDesc", { version: a.manifest.version, description: a.manifest.description }) : t("settings.version", { version: a.manifest.version }))} />
              <button className="tv-settings-row tv-settings-row-sub" onFocus={() => onHelp(t("settings.tv.addons.removeHelp", { name: a.manifest.name }))} onBlur={() => armed && setArmedRemove(null)} onClick={() => (armed ? remove.mutate(a.manifest.id) : setArmedRemove(a.manifest.id))}>
                <span className="tv-settings-label">{armed ? t("settings.tv.addons.confirmRemove", { name: a.manifest.name }) : t("settings.tv.addons.removeBtn", { name: a.manifest.name })}</span>
              </button>
            </div>
          );
        })
      )}
    </>
  );
}

const SettingRow = memo(function SettingRow({ id, first, onHelp }: { id: string; first?: boolean; onHelp: (text: string | undefined) => void }) {
  const t = useT();
  const { def, value, set } = useSetting(id);
  const fromProfile = useLimitFromProfile();
  const viewing = useViewingLimit();
  const onOff = useMemo<Choice<boolean>[]>(() => [{ value: false, label: t("common.off") }, { value: true, label: t("common.on") }], [t]);
  const control = def.control;
  if (value === undefined || !control) return null;
  const label = def.tv ?? def.title;
  if (fromProfile && (id === "viewingLimit" || id === "viewingHideUnrated")) {
    const shown = id === "viewingLimit" ? limitLabel(viewing.limit) : viewing.hideUnrated ? t("common.on") : t("common.off");
    return (
      <button className="tv-settings-row" data-nav-default={first || undefined} onFocus={() => onHelp(def.caption ?? SET_IN_PROFILE)} aria-label={`${label}: ${shown}. ${SET_IN_PROFILE}`}>
        <span className="tv-settings-label">{label}</span><span className="tv-settings-value"><span>{shown} · {SET_IN_PROFILE}</span></span>
      </button>
    );
  }
  const focus = () => onHelp(def.caption);
  if (control.kind === "toggle") return <Row label={label} choices={onOff} isToggle value={!!value} onChange={set} first={first} onFocus={focus} />;
  if (control.kind === "choice") return <Row label={label} choices={choicesOf(control, value)} value={value} onChange={set} first={first} onFocus={focus} />;
  const shown = shownNumber(control, Number(value));
  return <Row label={label} choices={tvNumberSteps(control, shown).map((n) => ({ value: n, label: numberLabel(control, n) }))} value={shown} onChange={(n) => set(storedNumber(control, n))} first={first} onFocus={focus} />;
});

function Row<T>({ label, choices, isToggle = false, value, onChange, first, onFocus }: { label: string; choices: Choice<T>[]; isToggle?: boolean; value: T; onChange: (v: T) => void; first?: boolean; onFocus?: () => void }) {
  const found = choices.findIndex((c) => c.value === value);
  const i = found < 0 ? 0 : found;
  const current = found < 0 ? String(value) : choices[i].label;
  const step = (by: number, wrap: boolean) => {
    const j = wrap ? (i + by + choices.length) % choices.length : i + by;
    if (j < 0 || j >= choices.length) return playSound("edge");
    onChange(choices[j].value);
    playSound("move");
  };
  return (
    <button className="tv-settings-row" data-nav-default={first || undefined} onFocus={onFocus} onKeyDown={(e: KeyboardEvent) => { if (e.key === "ArrowLeft" || e.key === "ArrowRight") { e.preventDefault(); e.stopPropagation(); step(e.key === "ArrowLeft" ? -1 : 1, isToggle); } }} onClick={() => step(1, true)} aria-label={`${label}: ${current}`}>
      <span className="tv-settings-label">{label}</span>
      <span className="tv-settings-value" data-on={isToggle ? (value as boolean) : undefined}>
        <ChevronLeft size={22} data-dim={!isToggle && i === 0} /><span>{current}</span><ChevronRight size={22} data-dim={!isToggle && i === choices.length - 1} />
      </span>
    </button>
  );
}
