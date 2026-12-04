import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Switch } from "../../components/ui/Switch";
import { TextField } from "../../components/ui/TextField";
import { Grid, Picture, Star } from "../../components/icons";
import { brandIcon } from "../../components/BrandIcon";
import { useEffect, useState } from "react";
import { api } from "../../lib/api";
import { errorCode } from "../../lib/errors";
import { keys, useSettings } from "../../lib/net";
import type { RatingsProviders, Settings as SettingsT, TmdbModules } from "../../lib/types";
import { Button } from "../../components/ui/Button";
import { Card, ExpandRow, FormRow, useExpanded, type Expandable } from "../../components/settings/rows";
import { useSecretsNote } from "../../components/settings/secretsNote";
import { useKeyGate, type KeyKind } from "../../components/settings/KeyWarning";
import { ListImport } from "../../components/settings/ListImport";
import { TraktImport } from "../../components/settings/TraktImport";
import { TraktSignIn } from "../../components/settings/TraktSignIn";
import { SimklImport } from "../../components/settings/SimklImport";
import { SimklSignIn } from "../../components/settings/SimklSignIn";
import { SettingRow } from "../../components/settings/SettingRow";
import { useThumbsAvailable } from "../../components/player/useLiveThumbs";
import { useFormFactor } from "../../lib/ui";
import {
  anilistAuthorizeUrl,
  linkAniList,
  linkMal,
  malSignInReady,
  NoPendingSignIn,
  NotASignIn,
  SignedOut,
  startMalSignIn,
  unlinkList,
  useListLink,
} from "../../lib/lists";
import { onTraktFull, setTraktWatchlist, traktReady, unlinkTrakt, useTraktLink } from "../../lib/trakt";
import { setSimklWatchlist, simklReady, unlinkSimkl, useSimklLink } from "../../lib/simkl";
import { TRAKT_NOTICE } from "../../lib/settings/catalog";

const AniListIcon = brandIcon("anilist");
const MalIcon = brandIcon("myanimelist");
const TraktIcon = brandIcon("trakt");
const SimklIcon = brandIcon("simkl");

/** Which warning a save needs: one for each key it sets that wasn't set to that before. */
function added(pairs: [next: string, before: string | null | undefined][]): KeyKind | null {
  const n = pairs.filter(([next, before]) => next && next !== (before ?? "")).length;
  return n === 0 ? null : n === 1 ? "key" : "keys";
}

export function ServicesPage() {
  const expand = useExpanded();
  const note = useSecretsNote();
  return (
    <Card footer={note}>
      <ArtworkRow {...expand("artwork")} />
      <RatingsRow {...expand("ratings")} />
      <PreviewsRow {...expand("previews")} />
      <AniListRow {...expand("anilist")} />
      <MalRow {...expand("mal")} />
      <TraktRow {...expand("trakt")} />
      <SimklRow {...expand("simkl")} />
      <AskRatingRow />
    </Card>
  );
}

/** "Ask for a rating after finishing" (components/player/RatingPrompt.tsx): only with Trakt or Simkl linked. */
function AskRatingRow() {
  const trakt = useTraktLink().state === "linked";
  const simkl = useSimklLink().state === "linked";
  return trakt || simkl ? <SettingRow id="askRating" /> : null;
}

const RATINGS_PROVIDERS: { key: keyof RatingsProviders; label: string }[] = [
  { key: "imdb", label: "IMDb" },
  { key: "tmdb", label: "TMDB" },
  { key: "rottenTomatoes", label: "Rotten Tomatoes" },
  { key: "metacritic", label: "Metacritic" },
  { key: "trakt", label: "Trakt" },
  { key: "letterboxd", label: "Letterboxd" },
  { key: "audience", label: "Audience Score" },
  { key: "mal", label: "MyAnimeList" },
];

const TMDB_MODULES: { key: keyof TmdbModules; label: string; caption: string }[] = [
  { key: "trailers", label: "Trailers", caption: "Trailer candidates and extras from TMDB videos" },
  { key: "artwork", label: "Artwork", caption: "Logo, backdrop, and poster images from TMDB" },
  { key: "basicInfo", label: "Basic Info", caption: "Description, genres, and rating from TMDB" },
  { key: "details", label: "Details", caption: "Runtime, status, country, language, and certification from TMDB" },
  { key: "credits", label: "Credits", caption: "Cast with photos, director, and writers from TMDB" },
  { key: "productions", label: "Productions", caption: "Production companies for movies from TMDB" },
  { key: "networks", label: "Networks", caption: "Networks for series from TMDB" },
  { key: "episodes", label: "Episodes", caption: "Episode titles, overviews, thumbnails, and ratings from TMDB" },
  { key: "moreLikeThis", label: "More Like This", caption: "TMDB recommendations on detail pages" },
  { key: "collections", label: "Collections", caption: "TMDB movie collections in release order" },
];

/** Rotten Tomatoes, Metacritic, Letterboxd, Trakt, IMDb, TMDB & MAL scores, from MDBList and/or OMDb. */
function RatingsRow(props: Expandable) {
  const qc = useQueryClient();
  const { data } = useSettings();
  const [mdb, setMdb] = useState("");
  const [omdb, setOmdb] = useState("");
  useEffect(() => setMdb(data?.mdblistKey ?? ""), [data?.mdblistKey]);
  useEffect(() => setOmdb(data?.omdbKey ?? ""), [data?.omdbKey]);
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
    <ExpandRow
      icon={Star}
      title="Critic and audience scores"
      caption="MDBList / OMDb"
      value={on ? "On" : "Off"}
      {...props}
    >
      <ServiceSwitch
        label="Use critic and audience scores"
        keyed={keyed}
        checked={on}
        disabled={false}
        onChange={(checked) => save.mutate({ ratingsEnabled: checked })}
      />
      <div className="settings-subcard">
        <label className="settings-subrow">
          <span className="settings-subrow-text">
            <span className="settings-subrow-title">Use Ratings on Hero</span>
            <span className="settings-subrow-caption">Show MDBList / OMDb ratings on the home hero</span>
          </span>
          <Switch
            checked={on && data.ratingsOnHero}
            disabled={!on}
            onChange={(checked) => save.mutate({ ratingsOnHero: checked })}
          />
        </label>
      </div>

      <h3 className="settings-subhead">API Keys</h3>
      <p className="settings-expand-text">
        A free key from <strong>mdblist.com</strong> (Preferences → API) adds IMDb, TMDB, Trakt, Letterboxd, Rotten
        Tomatoes, its audience score, Metacritic and MyAnimeList. A free key from <strong>omdbapi.com</strong> adds
        Rotten Tomatoes and Metacritic. Either works; with both, OMDb fills any gaps.
      </p>
      <form
        className="settings-expand-form settings-expand-form-stack"
        onSubmit={(e) => {
          e.preventDefault();
          const [m, o] = [mdb.trim(), omdb.trim()];
          gate.guard(
            added([
              [m, data.mdblistKey],
              [o, data.omdbKey],
            ]),
            () => save.mutate({ mdblistKey: m || null, omdbKey: o || null }),
          );
        }}
      >
        <TextField
          type="password"
          placeholder="MDBList key"
          aria-label="MDBList key"
          value={mdb}
          onChange={setMdb}
          spellCheck={false}
          autoComplete="off"
        />
        <TextField
          type="password"
          placeholder="OMDb key"
          aria-label="OMDb key"
          value={omdb}
          onChange={setOmdb}
          spellCheck={false}
          autoComplete="off"
        />
        <Button variant="primary" disabled={!dirty || save.isPending}>
          {save.isPending ? "Saving…" : "Save"}
        </Button>
      </form>
      {gate.warning}

      <h3 className="settings-subhead">External Ratings Providers</h3>
      <div className="settings-subcard">
        {RATINGS_PROVIDERS.map(({ key, label }) => (
          <label key={key} className="settings-subrow">
            <span className="settings-subrow-title">{label}</span>
            <Switch
              checked={on && (providers?.[key] ?? true)}
              disabled={!on}
              onChange={(checked) => toggleProvider(key, checked)}
            />
          </label>
        ))}
      </div>
    </ExpandRow>
  );
}

/**
 * The profile's AniList account (#83): signed in through AniList's page, whose code is pasted back
 * here. The link stays on this device, in the system's keychain, and is never synced.
 */
function AniListRow(props: Expandable) {
  const { space, link, state } = useListLink("anilist");
  const [code, setCode] = useState("");
  const url = anilistAuthorizeUrl();
  const signIn = useMutation({
    mutationFn: (text: string) => linkAniList(space, text),
    onSuccess: () => setCode(""),
  });
  const unlink = useMutation({ mutationFn: () => unlinkList("anilist", space) });
  if (state === undefined) return null;
  const error = signIn.error
    ? signIn.error instanceof NotASignIn
      ? "That isn't the code AniList shows. Copy the whole code and paste it again."
      : signIn.error instanceof SignedOut
        ? "AniList didn't accept that code. Open AniList and sign in again."
        : "Couldn't reach AniList. Check your connection."
    : null;

  return (
    <ExpandRow
      icon={AniListIcon}
      title="AniList"
      setting="anilist"
      value={state === "linked" ? "Linked" : state === "none" ? "Off" : "Sign in again"}
      {...props}
    >
      {state === "linked" && link ? (
        <>
          <p className="settings-expand-text">
            Linked as <strong>{link.userName || "your AniList account"}</strong>. The sign-in stays on this device and lasts a year.
          </p>
          <div className="settings-expand-form">
            <Button variant="danger" disabled={unlink.isPending} onClick={() => unlink.mutate()}>
              {unlink.isPending ? "Unlinking…" : "Unlink"}
            </Button>
          </div>
          <ListImport service="anilist" space={space} />
        </>
      ) : !url ? (
        <p className="settings-expand-text">Not set up in this build: signing in to AniList needs Polarity registered with AniList first.</p>
      ) : (
        <>
          <p className="settings-expand-text">
            {state === "expired"
              ? "The sign-in to AniList has run out. "
              : state === "refused"
                ? "AniList no longer accepts this sign-in. "
                : ""}
            Open AniList, allow Polarity, then copy the code AniList shows and paste it here. The sign-in stays on this device.
          </p>
          <div className="settings-expand-form">
            <Button variant="glass" onClick={() => void api.openExternal(url)}>
              Open AniList
            </Button>
          </div>
          <FormRow
            look="expand"
            type="password"
            placeholder="Paste the code"
            aria-label="AniList code"
            autoComplete="off"
            value={code}
            onChange={(v) => {
              setCode(v);
              signIn.reset();
            }}
            submit="Link"
            pending={signIn.isPending}
            pendingLabel="Linking…"
            onSubmit={(text) => signIn.mutate(text)}
          />
          {error && <p className="settings-expand-text settings-error">{error}</p>}
        </>
      )}
      {unlink.isError && <p className="settings-expand-text settings-error">Couldn't unlink. Try again.</p>}
    </ExpandRow>
  );
}

/**
 * The profile's MyAnimeList account (#84): signed in on MAL's page, which then sends the browser to
 * an address that doesn't load; that address, with its code, is pasted back here. The link stays
 * on this device, in the system's keychain, is never synced, and renews itself while it is used.
 */
function MalRow(props: Expandable) {
  const { space, link, state } = useListLink("mal");
  const [pasted, setPasted] = useState("");
  const signIn = useMutation({
    mutationFn: (text: string) => linkMal(space, text),
    onSuccess: () => setPasted(""),
  });
  const unlink = useMutation({ mutationFn: () => unlinkList("mal", space) });
  if (state === undefined) return null;
  const open = () => {
    const url = startMalSignIn(space);
    if (url) void api.openExternal(url);
  };
  const error = signIn.error
    ? signIn.error instanceof NoPendingSignIn
      ? "Open MyAnimeList first, then paste the address here within half an hour."
      : signIn.error instanceof NotASignIn
        ? "That isn't the address MyAnimeList sent you to. Copy the whole address and paste it again."
        : signIn.error instanceof SignedOut
          ? "MyAnimeList didn't accept that sign-in. Open MyAnimeList and sign in again."
          : "Couldn't reach MyAnimeList. Check your connection."
    : null;

  return (
    <ExpandRow
      icon={MalIcon}
      title="MyAnimeList"
      setting="mal"
      value={state === "linked" ? "Linked" : state === "none" ? "Off" : "Sign in again"}
      {...props}
    >
      {state === "linked" && link ? (
        <>
          <p className="settings-expand-text">
            Linked as <strong>{link.userName || "your MyAnimeList account"}</strong>. The sign-in stays on this device and renews itself while you use
            Polarity at least once a month.
          </p>
          <div className="settings-expand-form">
            <Button variant="danger" disabled={unlink.isPending} onClick={() => unlink.mutate()}>
              {unlink.isPending ? "Unlinking…" : "Unlink"}
            </Button>
          </div>
          <ListImport service="mal" space={space} />
        </>
      ) : !malSignInReady() ? (
        <p className="settings-expand-text">Not set up in this build: signing in to MyAnimeList needs Polarity registered with MyAnimeList first.</p>
      ) : (
        <>
          <p className="settings-expand-text">
            {state === "expired"
              ? "The sign-in to MyAnimeList has run out. "
              : state === "refused"
                ? "MyAnimeList no longer accepts this sign-in. "
                : ""}
            Open MyAnimeList and allow Polarity. Your browser then goes to a page that doesn't load: copy its whole address and paste it here. The
            sign-in stays on this device.
          </p>
          <div className="settings-expand-form">
            <Button variant="glass" onClick={open}>
              Open MyAnimeList
            </Button>
          </div>
          <FormRow
            look="expand"
            type="password"
            placeholder="Paste the address"
            aria-label="MyAnimeList address"
            autoComplete="off"
            value={pasted}
            onChange={(v) => {
              setPasted(v);
              signIn.reset();
            }}
            submit="Link"
            pending={signIn.isPending}
            pendingLabel="Linking…"
            onSubmit={(text) => signIn.mutate(text)}
          />
          {error && <p className="settings-expand-text settings-error">{error}</p>}
        </>
      )}
      <p className="settings-expand-text t-caption">Uses the MyAnimeList API.</p>
      {unlink.isError && <p className="settings-expand-text settings-error">Couldn't unlink. Try again.</p>}
    </ExpandRow>
  );
}

/**
 * The profile's Trakt account (#85): signed in with a code entered on Trakt's site. The link stays
 * on this device, in the system's keychain, is never synced, and renews itself while it is used.
 */
function TraktRow(props: Expandable) {
  const { space, link, state } = useTraktLink();
  const unlink = useMutation({ mutationFn: () => unlinkTrakt(space) });
  const watchlist = useMutation({ mutationFn: (on: boolean) => setTraktWatchlist(space, on) });
  const [full, setFull] = useState(false);
  useEffect(() => onTraktFull((list) => list === "watchlist" && setFull(true)), []);
  if (state === undefined) return null;

  return (
    <ExpandRow
      icon={TraktIcon}
      title="Trakt"
      setting="trakt"
      value={state === "linked" ? "Linked" : state === "none" ? "Off" : "Sign in again"}
      {...props}
    >
      {state === "linked" && link ? (
        <>
          <p className="settings-expand-text">
            Linked as <strong>{link.name}</strong>. The sign-in stays on this device and renews itself while you use Polarity at least once every few
            months.
          </p>
          <div className="settings-expand-form">
            <Button variant="danger" disabled={unlink.isPending} onClick={() => unlink.mutate()}>
              {unlink.isPending ? "Unlinking…" : "Unlink"}
            </Button>
          </div>
          <label className="settings-expand-toggle">
            <span>Keep the library and the Trakt watchlist in step</span>
            <Switch checked={!!link.watchlist} disabled={watchlist.isPending} onChange={(on) => watchlist.mutate(on)} />
          </label>
          {full && (
            <p className="settings-expand-text settings-error" role="alert">
              Your Trakt watchlist is full, so some titles weren't added. Trakt's free accounts hold a limited number of titles.
            </p>
          )}
          <TraktImport space={space} />
        </>
      ) : !traktReady() ? (
        <p className="settings-expand-text">Not set up in this build: signing in to Trakt needs Polarity registered with Trakt first.</p>
      ) : (
        <>
          {state === "refused" && <p className="settings-expand-text">Trakt no longer accepts this sign-in.</p>}
          <TraktSignIn space={space} />
        </>
      )}
      <p className="settings-expand-text t-caption">{TRAKT_NOTICE}</p>
      {unlink.isError && <p className="settings-expand-text settings-error">Couldn't unlink. Try again.</p>}
    </ExpandRow>
  );
}

/**
 * The profile's Simkl account (#86): signed in with a code entered on Simkl's site. The link stays
 * on this device, in the system's keychain, is never synced, and renews itself while it is used.
 */
function SimklRow(props: Expandable) {
  const { space, link, state } = useSimklLink();
  const unlink = useMutation({ mutationFn: () => unlinkSimkl(space) });
  const watchlist = useMutation({ mutationFn: (on: boolean) => setSimklWatchlist(space, on) });
  if (state === undefined) return null;

  return (
    <ExpandRow
      icon={SimklIcon}
      title="Simkl"
      setting="simkl"
      value={state === "linked" ? "Linked" : state === "none" ? "Off" : "Sign in again"}
      {...props}
    >
      {state === "linked" && link ? (
        <>
          <p className="settings-expand-text">
            Linked as <strong>{link.name}</strong>. The sign-in stays on this device and renews itself while you use Polarity at least once every few
            months.
          </p>
          <div className="settings-expand-form">
            <Button variant="danger" disabled={unlink.isPending} onClick={() => unlink.mutate()}>
              {unlink.isPending ? "Unlinking…" : "Unlink"}
            </Button>
          </div>
          <label className="settings-expand-toggle">
            <span>Keep the library and Simkl's Plan to Watch in step</span>
            <Switch checked={!!link.watchlist} disabled={watchlist.isPending} onChange={(on) => watchlist.mutate(on)} />
          </label>
          <SimklImport space={space} />
        </>
      ) : !simklReady() ? (
        <p className="settings-expand-text">Not set up in this build: signing in to Simkl needs Polarity registered with Simkl first.</p>
      ) : (
        <>
          {state === "refused" && <p className="settings-expand-text">Simkl no longer accepts this sign-in.</p>}
          <SimklSignIn space={space} />
        </>
      )}
      {unlink.isError && <p className="settings-expand-text settings-error">Couldn't unlink. Try again.</p>}
    </ExpandRow>
  );
}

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

function ArtworkRow(props: Expandable) {
  const qc = useQueryClient();
  const { data } = useSettings();
  const [key, setKey] = useState("");
  const [lang, setLang] = useState("");
  useEffect(() => setKey(data?.tmdbKey ?? ""), [data?.tmdbKey]);
  useEffect(() => setLang(data?.language ?? "en-US"), [data?.language]);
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
    <ExpandRow
      icon={Picture}
      title="Artwork and episode info"
      caption="TMDB"
      value={on ? "On" : "Off"}
      {...props}
    >
      <ServiceSwitch
        label="Use TMDB"
        keyed={keyed}
        checked={on}
        disabled={false}
        onChange={(checked) => save.mutate({ tmdbEnabled: checked })}
      />
      <p className="settings-expand-text">
        Free key from themoviedb.org (Settings → API).
      </p>
      <FormRow
        look="expand"
        type="password"
        placeholder="Paste your key"
        autoComplete="off"
        value={key}
        onChange={setKey}
        saved={data.tmdbKey ?? ""}
        pending={save.isPending}
        pendingLabel="Saving…"
        onSubmit={(k) => gate.guard(added([[k, data.tmdbKey]]), () => save.mutate({ tmdbKey: k || null }))}
      />
      {gate.warning}

      <h3 className="settings-subhead">Localization</h3>
      <div className="settings-subcard settings-subcard-pad">
        <div className="settings-subrow-text">
          <span className="settings-subrow-title">Language</span>
          <span className="settings-subrow-caption">TMDB metadata language for title, logo, and enabled fields (e.g. en-US, de-DE, ja-JP)</span>
        </div>
        <FormRow
          look="expand"
          placeholder="en-US"
          aria-label="TMDB language code"
          autoComplete="off"
          value={lang}
          onChange={setLang}
          saved={data.language}
          pending={save.isPending}
          pendingLabel="Saving…"
          onSubmit={(code) => save.mutate({ language: code || "en-US" })}
        />
      </div>

      <h3 className="settings-subhead">Modules</h3>
      <div className="settings-subcard">
        <label className="settings-subrow">
          <span className="settings-subrow-text">
            <span className="settings-subrow-title">Anime Catalogs</span>
            <span className="settings-subrow-caption">TMDB Discover for evergreen anime shelves (off uses AniList)</span>
          </span>
          <Switch
            checked={on && data.tmdbAnimeCatalogs}
            disabled={!on}
            onChange={(checked) => save.mutate({ tmdbAnimeCatalogs: checked })}
          />
        </label>
        {TMDB_MODULES.map(({ key: modKey, label, caption }) => (
          <label key={modKey} className="settings-subrow">
            <span className="settings-subrow-text">
              <span className="settings-subrow-title">{label}</span>
              <span className="settings-subrow-caption">{caption}</span>
            </span>
            <Switch
              checked={on && (modules?.[modKey] ?? true)}
              disabled={!on}
              onChange={(checked) => toggleModule(modKey, checked)}
            />
          </label>
        ))}
      </div>
    </ExpandRow>
  );
}

/**
 * A service's own on/off, above its key: off, the key stays saved but isn't used, so turning it back on needs
 * no pasting. Without a key there's nothing to turn on.
 */
function ServiceSwitch({
  label,
  keyed,
  checked,
  disabled,
  onChange,
}: {
  label: string;
  keyed: boolean;
  checked: boolean;
  disabled: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className="settings-expand-toggle">
      <span>{label}</span>
      <Switch checked={checked} disabled={!keyed || disabled} onChange={onChange} />
    </label>
  );
}

/** Seek-bar thumbnails: built-in keyless mpv generator with optional Seekr cloud sprites. */
function PreviewsRow(props: Expandable) {
  const qc = useQueryClient();
  const phone = useFormFactor().form === "phone";
  const { data } = useSettings();
  const builtIn = useThumbsAvailable();
  const [key, setKey] = useState("");
  useEffect(() => setKey(data?.seekrKey ?? ""), [data?.seekrKey]);
  const verify = useMutation({ mutationFn: (k: string) => api.seekrValidate(k) });
  const save = useSaveSettings(() => qc.invalidateQueries({ queryKey: keys.seekrAll }));
  const gate = useKeyGate();
  if (!data) return null;

  const hasKey = !!data.seekrKey;
  const canShow = hasKey || builtIn;
  const saved = (data.seekrKey ?? "") === key.trim();
  const status = verify.isPending
    ? "Checking…"
    : verify.data
      ? "Key accepted."
      : verify.isSuccess
        ? "That key wasn't accepted."
        : verify.isError
          ? "Couldn't reach Seekr. Check your connection."
          : null;

  const caption = hasKey ? (builtIn ? "Seekr · built-in fallback" : "Seekr") : builtIn ? "Built-in (mpv)" : "Seekr";

  const toggle = (
    <label className="settings-expand-toggle">
      <span>Show previews</span>
      <Switch checked={canShow && data.seekPreviews} disabled={!canShow} onChange={(on) => save.mutate({ seekPreviews: on })} />
    </label>
  );

  return (
    <ExpandRow
      icon={Grid}
      title="Timeline previews"
      caption={caption}
      value={canShow && data.seekPreviews ? "On" : "Off"}
      {...props}
    >
      <p className="settings-expand-text">
        {builtIn
          ? "Generated locally from the video. Add an optional key from seekr.tv for instant sprite sheets."
          : "Key from seekr.tv."}
      </p>
      {phone && canShow && toggle}
      <form
        className="settings-expand-form"
        onSubmit={(e) => {
          e.preventDefault();
          const k = key.trim();
          if (k) verify.mutate(k);
          gate.guard(added([[k, data.seekrKey]]), () => save.mutate({ seekrKey: k || null, seekPreviews: k ? true : data.seekPreviews }));
        }}
      >
        <TextField
          type="password"
          placeholder="Paste your key"
          value={key}
          onChange={(v) => {
            setKey(v);
            verify.reset();
          }}
          spellCheck={false}
          autoComplete="off"
        />
        <Button variant="primary" disabled={saved && !key}>
          {saved && key ? "Check" : "Save"}
        </Button>
      </form>
      {gate.warning}
      {status && (
        <p className={`settings-expand-text${(verify.isSuccess && !verify.data) || verify.isError ? " settings-error" : ""}`}>
          {status}
        </p>
      )}
      {!phone && toggle}
    </ExpandRow>
  );
}
