import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState, type ReactNode } from "react";
import { brandIcon } from "../../components/BrandIcon";
import { Grid, Picture, Star, type Icon as IconT } from "../../components/icons";
import { useThumbsAvailable } from "../../components/player/useLiveThumbs";
import { useKeyGate, type KeyKind } from "../../components/settings/KeyWarning";
import { ListImport } from "../../components/settings/ListImport";
import { Card, ExpandRow, FormRow, useExpanded, type Expandable } from "../../components/settings/rows";
import { useSecretsNote } from "../../components/settings/secretsNote";
import { SettingRow } from "../../components/settings/SettingRow";
import { SimklImport } from "../../components/settings/SimklImport";
import { SimklSignIn } from "../../components/settings/SimklSignIn";
import { TraktImport } from "../../components/settings/TraktImport";
import { TraktSignIn } from "../../components/settings/TraktSignIn";
import { LinkedServiceRow, PasteSignIn, SubToggleRow, useSyncedField } from "../../components/shared/settingsShared";
import { Button } from "../../components/ui/Button";
import { Switch } from "../../components/ui/Switch";
import { TextField } from "../../components/ui/TextField";
import { api } from "../../lib/api";
import { errorCode } from "../../lib/errors";
import { anilistAuthorizeUrl, linkAniList, linkMal, malSignInReady, NoPendingSignIn, NotASignIn, SignedOut, startMalSignIn, unlinkList, useListLink } from "../../lib/lists";
import { keys, useSettings } from "../../lib/net";
import { TRAKT_NOTICE } from "../../lib/settings/catalog";
import { setSimklWatchlist, simklReady, unlinkSimkl, useSimklLink } from "../../lib/simkl";
import { onTraktFull, setTraktWatchlist, traktReady, unlinkTrakt, useTraktLink } from "../../lib/trakt";
import type { RatingsProviders, Settings as SettingsT, TmdbModules } from "../../lib/types";
import { useFormFactor } from "../../lib/ui";

const AniListIcon = brandIcon("anilist");
const MalIcon = brandIcon("myanimelist");
const TraktIcon = brandIcon("trakt");
const SimklIcon = brandIcon("simkl");

const added = (pairs: [string, string | null | undefined][]): KeyKind | null => {
  const n = pairs.filter(([next, before]) => next && next !== (before ?? "")).length;
  return n === 0 ? null : n === 1 ? "key" : "keys";
};

/** Optimistically saves settings (matching `settingsMutation`) and runs targeted invalidations. */
function useSaveSettings(after?: (patch: Partial<SettingsT>, previous: SettingsT | undefined) => void) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: async (patch: Partial<SettingsT>) => {
      const current = qc.getQueryData<SettingsT>(keys.settings) ?? (await api.settings());
      return api.saveSettings({ ...current, ...patch });
    },
    onMutate: async (patch: Partial<SettingsT>) => {
      await qc.cancelQueries({ queryKey: keys.settings });
      const previous = qc.getQueryData<SettingsT>(keys.settings);
      if (previous) qc.setQueryData(keys.settings, { ...previous, ...patch });
      return { previous };
    },
    onError: (e: unknown, _patch: Partial<SettingsT>, ctx: { previous?: SettingsT } | undefined) => {
      if (errorCode(e) !== "save_failed" && ctx?.previous) qc.setQueryData(keys.settings, ctx.previous);
    },
    onSuccess: (saved, patch, ctx) => {
      qc.setQueryData(keys.settings, saved);
      after?.(patch, ctx?.previous);
    },
  });
}

const ServiceSwitch = ({ label, keyed, checked, disabled, onChange }: { label: string; keyed: boolean; checked: boolean; disabled: boolean; onChange: (v: boolean) => void }) => (
  <label className="settings-expand-toggle"><span>{label}</span><Switch checked={checked} disabled={!keyed || disabled} onChange={onChange} /></label>
);

export function ServicesPage() {
  const expand = useExpanded();
  const note = useSecretsNote();
  const trakt = useTraktLink();
  const simkl = useSimklLink();
  return (
    <Card footer={note}>
      <ArtworkRow {...expand("artwork")} />
      <RatingsRow {...expand("ratings")} />
      <PreviewsRow {...expand("previews")} />
      <ListLinkedRow service="anilist" icon={AniListIcon} title="AniList" {...expand("anilist")} />
      <ListLinkedRow service="mal" icon={MalIcon} title="MyAnimeList" {...expand("mal")} />
      <TraktRow linkState={trakt} {...expand("trakt")} />
      <DeviceTrackerRow
        icon={SimklIcon} title="Simkl" setting="simkl" linkState={simkl} ready={simklReady()}
        onUnlink={() => unlinkSimkl(simkl.space)} onWatchlist={(on) => setSimklWatchlist(simkl.space, on)}
        watchlistLabel="Keep the library and Simkl's Plan to Watch in step"
        importEl={<SimklImport space={simkl.space} />} signInEl={<SimklSignIn space={simkl.space} />}
        {...expand("simkl")}
      />
      {(trakt.state === "linked" || simkl.state === "linked") && <SettingRow id="askRating" />}
    </Card>
  );
}

const RATINGS_PROVIDERS: [keyof RatingsProviders, string][] = [
  ["imdb", "IMDb"], ["tmdb", "TMDB"], ["rottenTomatoes", "Rotten Tomatoes"], ["metacritic", "Metacritic"],
  ["trakt", "Trakt"], ["letterboxd", "Letterboxd"], ["audience", "Audience Score"], ["mal", "MyAnimeList"],
];

const TMDB_MODULES: [keyof TmdbModules, string, string][] = [
  ["trailers", "Trailers", "Trailer candidates and extras from TMDB videos"],
  ["artwork", "Artwork", "Logo, backdrop, and poster images from TMDB"],
  ["basicInfo", "Basic Info", "Description, genres, and rating from TMDB"],
  ["details", "Details", "Runtime, status, country, language, and certification from TMDB"],
  ["credits", "Credits", "Cast with photos, director, and writers from TMDB"],
  ["productions", "Productions", "Production companies for movies from TMDB"],
  ["networks", "Networks", "Networks for series from TMDB"],
  ["episodes", "Episodes", "Episode titles, overviews, thumbnails, and ratings from TMDB"],
  ["moreLikeThis", "More Like This", "TMDB recommendations on detail pages"],
  ["collections", "Collections", "TMDB movie collections in release order"],
];

function RatingsRow(props: Expandable) {
  const qc = useQueryClient();
  const { data } = useSettings();
  const [mdb, setMdb] = useSyncedField(data?.mdblistKey);
  const [omdb, setOmdb] = useSyncedField(data?.omdbKey);
  const save = useSaveSettings(() => qc.invalidateQueries({ queryKey: keys.ratingsAll }));
  const gate = useKeyGate();
  if (!data) return null;
  const keyed = !!(data.mdblistKey || data.omdbKey);
  const on = keyed && data.ratingsEnabled !== false;
  const dirty = mdb.trim() !== (data.mdblistKey ?? "") || omdb.trim() !== (data.omdbKey ?? "");
  const providers = data.ratingsProviders;
  const toggleProvider = (key: keyof RatingsProviders, checked: boolean) => {
    const latest = qc.getQueryData<SettingsT>(keys.settings)?.ratingsProviders ?? providers;
    save.mutate({ ratingsProviders: { ...latest, [key]: checked } });
  };

  return (
    <ExpandRow icon={Star} title="Critic and audience scores" caption="MDBList / OMDb" value={on ? "On" : "Off"} {...props}>
      <ServiceSwitch label="Use critic and audience scores" keyed={keyed} checked={on} disabled={false} onChange={(v) => save.mutate({ ratingsEnabled: v })} />
      <div className="settings-subcard">
        <SubToggleRow title="Use Ratings on Hero" caption="Show MDBList / OMDb ratings on the home hero" checked={on && data.ratingsOnHero} disabled={!on} onChange={(v) => save.mutate({ ratingsOnHero: v })} />
      </div>
      <h3 className="settings-subhead">API Keys</h3>
      <p className="settings-expand-text">
        A free key from <strong>mdblist.com</strong> (Preferences → API) adds IMDb, TMDB, Trakt, Letterboxd, Rotten Tomatoes, its audience score, Metacritic and MyAnimeList. A free key from <strong>omdbapi.com</strong> adds Rotten Tomatoes and Metacritic. Either works; with both, OMDb fills any gaps.
      </p>
      <form className="settings-expand-form settings-expand-form-stack" onSubmit={(e) => { e.preventDefault(); const [m, o] = [mdb.trim(), omdb.trim()]; gate.guard(added([[m, data.mdblistKey], [o, data.omdbKey]]), () => save.mutate({ mdblistKey: m || null, omdbKey: o || null })); }}>
        <TextField type="password" placeholder="MDBList key" aria-label="MDBList key" value={mdb} onChange={setMdb} spellCheck={false} autoComplete="off" />
        <TextField type="password" placeholder="OMDb key" aria-label="OMDb key" value={omdb} onChange={setOmdb} spellCheck={false} autoComplete="off" />
        <Button variant="primary" disabled={!dirty || save.isPending}>{save.isPending ? "Saving…" : "Save"}</Button>
      </form>
      {gate.warning}
      <h3 className="settings-subhead">External Ratings Providers</h3>
      <div className="settings-subcard">
        {RATINGS_PROVIDERS.map(([key, label]) => (
          <SubToggleRow key={key} title={label} checked={on && (providers?.[key] ?? true)} disabled={!on} onChange={(v) => toggleProvider(key, v)} />
        ))}
      </div>
    </ExpandRow>
  );
}

function ListLinkedRow({ service, icon, title, ...props }: Expandable & { service: "anilist" | "mal"; icon: IconT; title: string }) {
  const { space, link, state } = useListLink(service);
  const ani = service === "anilist";
  const aniUrl = ani ? anilistAuthorizeUrl() : null;
  const prefix = state === "expired" ? `The sign-in to ${title} has run out. ` : state === "refused" ? `${title} no longer accepts this sign-in. ` : "";
  return (
    <LinkedServiceRow
      icon={icon} title={title} setting={service} state={state}
      accountName={link ? link.userName || `your ${title} account` : undefined}
      linkedNote={ani ? "The sign-in stays on this device and lasts a year." : "The sign-in stays on this device and renews itself while you use Polarity at least once a month."}
      ready={ani ? !!aniUrl : malSignInReady()}
      unconfiguredNote={`Not set up in this build: signing in to ${title} needs Polarity registered with ${title} first.`}
      onUnlink={() => unlinkList(service, space)}
      linkedContent={<ListImport service={service} space={space} />}
      signedOutContent={
        <PasteSignIn
          intro={ani
            ? `${prefix}Open AniList, allow Polarity, then copy the code AniList shows and paste it here. The sign-in stays on this device.`
            : `${prefix}Open MyAnimeList and allow Polarity. Your browser then goes to a page that doesn't load: copy its whole address and paste it here. The sign-in stays on this device.`}
          openLabel={`Open ${title}`}
          onOpen={() => { const url = ani ? aniUrl : startMalSignIn(space); if (url) void api.openExternal(url); }}
          placeholder={ani ? "Paste the code" : "Paste the address"}
          ariaLabel={ani ? "AniList code" : "MyAnimeList address"}
          onLink={(text) => (ani ? linkAniList(space, text) : linkMal(space, text))}
          formatError={(e) =>
            !ani && e instanceof NoPendingSignIn ? "Open MyAnimeList first, then paste the address here within half an hour."
            : e instanceof NotASignIn ? (ani ? "That isn't the code AniList shows. Copy the whole code and paste it again." : "That isn't the address MyAnimeList sent you to. Copy the whole address and paste it again.")
            : e instanceof SignedOut ? `${title} didn't accept that ${ani ? "code" : "sign-in"}. Open ${title} and sign in again.`
            : `Couldn't reach ${title}. Check your connection.`
          }
        />
      }
      footer={!ani ? <p className="settings-expand-text t-caption">Uses the MyAnimeList API.</p> : undefined}
      {...props}
    />
  );
}

function TraktRow({ linkState, ...props }: Expandable & { linkState: ReturnType<typeof useTraktLink> }) {
  const [full, setFull] = useState(false);
  useEffect(() => onTraktFull((list) => list === "watchlist" && setFull(true)), []);
  return (
    <DeviceTrackerRow
      icon={TraktIcon} title="Trakt" setting="trakt" linkState={linkState} ready={traktReady()}
      onUnlink={() => unlinkTrakt(linkState.space)} onWatchlist={(on) => setTraktWatchlist(linkState.space, on)}
      watchlistLabel="Keep the library and the Trakt watchlist in step"
      extraLinked={full && <p className="settings-expand-text settings-error" role="alert">Your Trakt watchlist is full, so some titles weren't added. Trakt's free accounts hold a limited number of titles.</p>}
      importEl={<TraktImport space={linkState.space} />} signInEl={<TraktSignIn space={linkState.space} />}
      footer={<p className="settings-expand-text t-caption">{TRAKT_NOTICE}</p>}
      {...props}
    />
  );
}

function DeviceTrackerRow({
  icon, title, setting, linkState: { link, state }, ready, onUnlink, onWatchlist, watchlistLabel, extraLinked, importEl, signInEl, footer, ...props
}: Expandable & {
  icon: IconT; title: string; setting: string; linkState: { link: { name: string; watchlist?: boolean } | null | undefined; state: "linked" | "none" | "expired" | "refused" | undefined };
  ready: boolean; onUnlink: () => Promise<unknown>; onWatchlist: (on: boolean) => Promise<unknown>; watchlistLabel: string;
  extraLinked?: ReactNode; importEl: ReactNode; signInEl: ReactNode; footer?: ReactNode;
}) {
  const watchlist = useMutation({ mutationFn: onWatchlist });
  return (
    <LinkedServiceRow
      icon={icon} title={title} setting={setting} state={state} accountName={link?.name}
      linkedNote="The sign-in stays on this device and renews itself while you use Polarity at least once every few months."
      ready={ready} unconfiguredNote={`Not set up in this build: signing in to ${title} needs Polarity registered with ${title} first.`}
      onUnlink={onUnlink}
      linkedContent={
        <>
          <label className="settings-expand-toggle"><span>{watchlistLabel}</span><Switch checked={!!link?.watchlist} disabled={watchlist.isPending} onChange={(on) => watchlist.mutate(on)} /></label>
          {extraLinked}
          {importEl}
        </>
      }
      signedOutContent={<>{state === "refused" && <p className="settings-expand-text">{title} no longer accepts this sign-in.</p>}{signInEl}</>}
      footer={footer}
      {...props}
    />
  );
}

function ArtworkRow(props: Expandable) {
  const qc = useQueryClient();
  const { data } = useSettings();
  const [key, setKey] = useSyncedField(data?.tmdbKey);
  const [lang, setLang] = useSyncedField(data?.language, "en-US");
  // Only invalidate the query namespaces affected by the specific setting or TMDB module that changed.
  const save = useSaveSettings((patch, previous) => {
    if (patch.tmdbEnabled !== undefined || patch.tmdbKey !== undefined || patch.language !== undefined) {
      for (const k of [keys.catalogAll, keys.discoverAll, keys.metaAll, keys.featured, keys.anime.catalogAll, ["recommend"], ["collection"]]) {
        qc.invalidateQueries({ queryKey: k });
      }
      return;
    }
    const targets = new Map<string, readonly unknown[]>();
    const add = (qk: readonly unknown[]) => targets.set(qk.join(":"), qk);
    if (patch.tmdbAnimeCatalogs !== undefined) add(keys.anime.catalogAll);
    if (patch.tmdbModules) {
      const prev = previous?.tmdbModules;
      for (const [k, v] of Object.entries(patch.tmdbModules) as [keyof TmdbModules, boolean][]) {
        if (prev && prev[k] === v) continue;
        if (k === "collections") add(["collection"]);
        else if (k === "moreLikeThis") add(["recommend"]);
        else if (k === "artwork" || k === "basicInfo") {
          add(keys.metaAll);
          add(keys.catalogAll);
          add(keys.discoverAll);
          add(keys.featured);
        } else {
          add(keys.metaAll);
        }
      }
    }
    for (const qk of targets.values()) qc.invalidateQueries({ queryKey: qk });
  });
  const gate = useKeyGate();
  if (!data) return null;
  const keyed = !!data.tmdbKey;
  const on = keyed && data.tmdbEnabled !== false;
  const modules = data.tmdbModules;
  const toggleModule = (mod: keyof TmdbModules, checked: boolean) => {
    const latest = qc.getQueryData<SettingsT>(keys.settings)?.tmdbModules ?? modules;
    save.mutate({ tmdbModules: { ...latest, [mod]: checked } });
  };

  return (
    <ExpandRow icon={Picture} title="Artwork and episode info" caption="TMDB" value={on ? "On" : "Off"} {...props}>
      <ServiceSwitch label="Use TMDB" keyed={keyed} checked={on} disabled={false} onChange={(v) => save.mutate({ tmdbEnabled: v })} />
      <p className="settings-expand-text">Free key from themoviedb.org (Settings → API).</p>
      <FormRow look="expand" type="password" placeholder="Paste your key" autoComplete="off" value={key} onChange={setKey} saved={data.tmdbKey ?? ""} pending={save.isPending} pendingLabel="Saving…" onSubmit={(k) => gate.guard(added([[k, data.tmdbKey]]), () => save.mutate({ tmdbKey: k || null }))} />
      {gate.warning}
      <h3 className="settings-subhead">Localization</h3>
      <div className="settings-subcard settings-subcard-pad">
        <div className="settings-subrow-text">
          <span className="settings-subrow-title">Language</span>
          <span className="settings-subrow-caption">TMDB metadata language for title, logo, and enabled fields (e.g. en-US, de-DE, ja-JP)</span>
        </div>
        <FormRow look="expand" placeholder="en-US" aria-label="TMDB language code" autoComplete="off" value={lang} onChange={setLang} saved={data.language} pending={save.isPending} pendingLabel="Saving…" onSubmit={(code) => save.mutate({ language: code || "en-US" })} />
      </div>
      <h3 className="settings-subhead">Modules</h3>
      <div className="settings-subcard">
        <SubToggleRow title="Anime Catalogs" caption="TMDB Discover for evergreen anime shelves (off uses AniList)" checked={on && data.tmdbAnimeCatalogs} disabled={!on} onChange={(v) => save.mutate({ tmdbAnimeCatalogs: v })} />
        {TMDB_MODULES.map(([modKey, label, caption]) => (
          <SubToggleRow key={modKey} title={label} caption={caption} checked={on && (modules?.[modKey] ?? true)} disabled={!on} onChange={(v) => toggleModule(modKey, v)} />
        ))}
      </div>
    </ExpandRow>
  );
}

function PreviewsRow(props: Expandable) {
  const qc = useQueryClient();
  const phone = useFormFactor().form === "phone";
  const { data } = useSettings();
  const builtIn = useThumbsAvailable();
  const [key, setKey] = useSyncedField(data?.seekrKey);
  const verify = useMutation({ mutationFn: (k: string) => api.seekrValidate(k) });
  const save = useSaveSettings(() => qc.invalidateQueries({ queryKey: keys.seekrAll }));
  const gate = useKeyGate();
  if (!data) return null;

  const hasKey = !!data.seekrKey;
  const canShow = hasKey || builtIn;
  const saved = (data.seekrKey ?? "") === key.trim();
  const status = verify.isPending ? "Checking…" : verify.data ? "Key accepted." : verify.isSuccess ? "That key wasn't accepted." : verify.isError ? "Couldn't reach Seekr. Check your connection." : null;
  const caption = hasKey ? (builtIn ? "Seekr · built-in fallback" : "Seekr") : builtIn ? "Built-in (mpv)" : "Seekr";
  const toggle = <label className="settings-expand-toggle"><span>Show previews</span><Switch checked={canShow && data.seekPreviews} disabled={!canShow} onChange={(on) => save.mutate({ seekPreviews: on })} /></label>;

  return (
    <ExpandRow icon={Grid} title="Timeline previews" caption={caption} value={canShow && data.seekPreviews ? "On" : "Off"} {...props}>
      <p className="settings-expand-text">{builtIn ? "Generated locally from the video. Add an optional key from seekr.tv for instant sprite sheets." : "Key from seekr.tv."}</p>
      {phone && canShow && toggle}
      <form className="settings-expand-form" onSubmit={(e) => { e.preventDefault(); const k = key.trim(); if (k) verify.mutate(k); gate.guard(added([[k, data.seekrKey]]), () => save.mutate({ seekrKey: k || null, seekPreviews: k ? true : data.seekPreviews })); }}>
        <TextField type="password" placeholder="Paste your key" value={key} onChange={(v) => { setKey(v); verify.reset(); }} spellCheck={false} autoComplete="off" />
        <Button variant="primary" disabled={saved && !key}>{saved && key ? "Check" : "Save"}</Button>
      </form>
      {gate.warning}
      {status && <p className={`settings-expand-text${(verify.isSuccess && !verify.data) || verify.isError ? " settings-error" : ""}`}>{status}</p>}
      {!phone && toggle}
    </ExpandRow>
  );
}
