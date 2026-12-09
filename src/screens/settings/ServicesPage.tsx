import { useMutation, useQueryClient } from "@tanstack/react-query";
import { Fragment, useEffect, useState, type ReactNode } from "react";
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
import { useT } from "../../lib/i18n";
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
  const t = useT();
  const expand = useExpanded();
  const note = useSecretsNote();
  const trakt = useTraktLink();
  const simkl = useSimklLink();
  return (
    <Card footer={note}>
      <ArtworkRow {...expand("artwork")} />
      <RatingsRow {...expand("ratings")} />
      <PreviewsRow {...expand("previews")} />
      <ListLinkedRow data-setting="anilist" service="anilist" icon={AniListIcon} title={t("settings.services.anilist.title")} {...expand("anilist")} />
      <ListLinkedRow data-setting="mal" service="mal" icon={MalIcon} title={t("settings.services.mal.title")} {...expand("mal")} />
      <TraktRow linkState={trakt} {...expand("trakt")} />
      <DeviceTrackerRow
        data-setting="simkl"
        icon={SimklIcon} title={t("settings.services.simkl.title")} linkState={simkl} ready={simklReady()}
        onUnlink={() => unlinkSimkl(simkl.space)} onWatchlist={(on) => setSimklWatchlist(simkl.space, on)}
        watchlistLabel={t("settings.services.simkl.watchlist")}
        importEl={<SimklImport space={simkl.space} />} signInEl={<SimklSignIn space={simkl.space} />}
        {...expand("simkl")}
      />
      {(trakt.state === "linked" || simkl.state === "linked") && <SettingRow id="askRating" />}
    </Card>
  );
}

const RATINGS_PROVIDERS: [keyof RatingsProviders, string | null][] = [
  ["imdb", "IMDb"], ["tmdb", "TMDB"], ["rottenTomatoes", "Rotten Tomatoes"], ["metacritic", "Metacritic"],
  ["trakt", "Trakt"], ["letterboxd", "Letterboxd"], ["audience", null], ["mal", "MyAnimeList"],
];

const TMDB_MODULE_KEYS = [
  ["trailers", "settings.services.artwork.mod.trailersTitle", "settings.services.artwork.mod.trailersCaption"],
  ["artwork", "settings.services.artwork.mod.artworkTitle", "settings.services.artwork.mod.artworkCaption"],
  ["basicInfo", "settings.services.artwork.mod.basicInfoTitle", "settings.services.artwork.mod.basicInfoCaption"],
  ["details", "detail.details", "settings.services.artwork.mod.detailsCaption"],
  ["credits", "settings.services.artwork.mod.creditsTitle", "settings.services.artwork.mod.creditsCaption"],
  ["productions", "settings.services.artwork.mod.productionsTitle", "settings.services.artwork.mod.productionsCaption"],
  ["networks", "settings.services.artwork.mod.networksTitle", "settings.services.artwork.mod.networksCaption"],
  ["episodes", "detail.episodes", "settings.services.artwork.mod.episodesCaption"],
  ["moreLikeThis", "detail.moreLikeThis", "settings.services.artwork.mod.moreLikeThisCaption"],
  ["collections", "settings.services.artwork.mod.collectionsTitle", "settings.services.artwork.mod.collectionsCaption"],
] as const;

function renderStrongTokens(text: string, tokens: Record<string, string>): ReactNode {
  const parts = text.split(/(\u0000[a-zA-Z]+\u0000)/);
  return parts.map((part, i) => {
    if (part.startsWith("\u0000") && part.endsWith("\u0000")) {
      const name = part.slice(1, -1);
      if (name in tokens) return <strong key={i}>{tokens[name]}</strong>;
    }
    return <Fragment key={i}>{part}</Fragment>;
  });
}

function RatingsRow(props: Expandable) {
  const t = useT();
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
  const mdbPlaceholder = t("settings.services.ratings.mdblistPlaceholder");
  const omdbPlaceholder = t("settings.services.ratings.omdbPlaceholder");

  return (
    <ExpandRow data-setting="ratingsKeys" icon={Star} title={t("settings.services.ratings.title")} caption={t("settings.services.ratings.caption")} value={on ? t("common.on") : t("common.off")} {...props}>
      <ServiceSwitch label={t("settings.services.ratings.useToggle")} keyed={keyed} checked={on} disabled={false} onChange={(v) => save.mutate({ ratingsEnabled: v })} />
      <div className="settings-subcard">
        <SubToggleRow title={t("settings.services.ratings.heroTitle")} caption={t("settings.services.ratings.heroCaption")} checked={on && data.ratingsOnHero} disabled={!on} onChange={(v) => save.mutate({ ratingsOnHero: v })} />
      </div>
      <h3 className="settings-subhead">{t("settings.services.ratings.apiKeysHeading")}</h3>
      <p className="settings-expand-text">
        {renderStrongTokens(t("settings.services.ratings.help", { mdblist: "\u0000mdblist\u0000", omdb: "\u0000omdb\u0000" }), { mdblist: "mdblist.com", omdb: "omdbapi.com" })}
      </p>
      <form className="settings-expand-form settings-expand-form-stack" onSubmit={(e) => { e.preventDefault(); const [m, o] = [mdb.trim(), omdb.trim()]; gate.guard(added([[m, data.mdblistKey], [o, data.omdbKey]]), () => save.mutate({ mdblistKey: m || null, omdbKey: o || null })); }}>
        <TextField type="password" placeholder={mdbPlaceholder} aria-label={mdbPlaceholder} value={mdb} onChange={setMdb} spellCheck={false} autoComplete="off" />
        <TextField type="password" placeholder={omdbPlaceholder} aria-label={omdbPlaceholder} value={omdb} onChange={setOmdb} spellCheck={false} autoComplete="off" />
        <Button variant="primary" disabled={!dirty || save.isPending}>{save.isPending ? t("settings.services.saving") : t("common.save")}</Button>
      </form>
      {gate.warning}
      <h3 className="settings-subhead">{t("settings.services.ratings.providersHeading")}</h3>
      <div className="settings-subcard">
        {RATINGS_PROVIDERS.map(([key, label]) => (
          <SubToggleRow key={key} title={label ?? t("settings.services.ratings.audienceScore")} checked={on && (providers?.[key] ?? true)} disabled={!on} onChange={(v) => toggleProvider(key, v)} />
        ))}
      </div>
    </ExpandRow>
  );
}

function ListLinkedRow({ service, icon, title, "data-setting": dataSetting, ...props }: Expandable & { service: "anilist" | "mal"; icon: IconT; title: string; "data-setting"?: string }) {
  const t = useT();
  const { space, link, state } = useListLink(service);
  const ani = service === "anilist";
  const aniUrl = ani ? anilistAuthorizeUrl() : null;
  const prefix = state === "expired"
    ? `${t("settings.services.list.expiredPrefix", { service: title })} `
    : state === "refused"
      ? `${t("settings.services.list.refusedPrefix", { service: title })} `
      : "";
  return (
    <LinkedServiceRow
      icon={icon} title={title} data-setting={dataSetting ?? service} state={state}
      accountName={link ? link.userName || t("settings.services.list.fallbackAccount", { service: title }) : undefined}
      linkedNote={ani ? t("settings.services.anilist.linkedNote") : t("settings.services.mal.linkedNote")}
      ready={ani ? !!aniUrl : malSignInReady()}
      unconfiguredNote={t("settings.services.unconfigured", { service: title })}
      onUnlink={() => unlinkList(service, space)}
      linkedContent={<ListImport service={service} space={space} />}
      signedOutContent={
        <PasteSignIn
          intro={`${prefix}${ani ? t("settings.services.anilist.intro") : t("settings.services.mal.intro")}`}
          openLabel={t("settings.services.deviceCode.openService", { service: title })}
          onOpen={() => { const url = ani ? aniUrl : startMalSignIn(space); if (url) void api.openExternal(url); }}
          placeholder={ani ? t("settings.services.anilist.pastePlaceholder") : t("settings.services.mal.pastePlaceholder")}
          ariaLabel={ani ? t("settings.services.anilist.codeAria") : t("settings.services.mal.addressAria")}
          onLink={(text) => (ani ? linkAniList(space, text) : linkMal(space, text))}
          formatError={(e) =>
            !ani && e instanceof NoPendingSignIn ? t("settings.services.mal.noPending")
            : e instanceof NotASignIn ? (ani ? t("settings.services.anilist.notCode") : t("settings.services.mal.notAddress"))
            : e instanceof SignedOut ? (ani ? t("settings.services.list.rejectedCode", { service: title }) : t("settings.services.list.rejectedSignIn", { service: title }))
            : t("settings.services.list.unreachable", { service: title })
          }
        />
      }
      footer={!ani ? <p className="settings-expand-text t-caption">{t("settings.services.mal.apiFooter")}</p> : undefined}
      {...props}
    />
  );
}

function TraktRow({ linkState, ...props }: Expandable & { linkState: ReturnType<typeof useTraktLink> }) {
  const t = useT();
  const [full, setFull] = useState(false);
  useEffect(() => onTraktFull((list) => list === "watchlist" && setFull(true)), []);
  return (
    <DeviceTrackerRow
      data-setting="trakt"
      icon={TraktIcon} title={t("settings.services.trakt.title")} linkState={linkState} ready={traktReady()}
      onUnlink={() => unlinkTrakt(linkState.space)} onWatchlist={(on) => setTraktWatchlist(linkState.space, on)}
      watchlistLabel={t("settings.services.trakt.watchlist")}
      extraLinked={full && <p className="settings-expand-text settings-error" role="alert">{t("settings.services.trakt.full")}</p>}
      importEl={<TraktImport space={linkState.space} />} signInEl={<TraktSignIn space={linkState.space} />}
      footer={<p className="settings-expand-text t-caption">{TRAKT_NOTICE}</p>}
      {...props}
    />
  );
}

function DeviceTrackerRow({
  icon, title, setting, "data-setting": dataSetting, linkState: { link, state }, ready, onUnlink, onWatchlist, watchlistLabel, extraLinked, importEl, signInEl, footer, ...props
}: Expandable & {
  icon: IconT; title: string; setting?: string; "data-setting"?: string; linkState: { link: { name: string; watchlist?: boolean } | null | undefined; state: "linked" | "none" | "expired" | "refused" | undefined };
  ready: boolean; onUnlink: () => Promise<unknown>; onWatchlist: (on: boolean) => Promise<unknown>; watchlistLabel: string;
  extraLinked?: ReactNode; importEl: ReactNode; signInEl: ReactNode; footer?: ReactNode;
}) {
  const t = useT();
  const watchlist = useMutation({ mutationFn: onWatchlist });
  return (
    <LinkedServiceRow
      icon={icon} title={title} data-setting={dataSetting ?? setting} state={state} accountName={link?.name}
      linkedNote={t("settings.services.trackerLinkedNote")}
      ready={ready} unconfiguredNote={t("settings.services.unconfigured", { service: title })}
      onUnlink={onUnlink}
      linkedContent={
        <>
          <label className="settings-expand-toggle"><span>{watchlistLabel}</span><Switch checked={!!link?.watchlist} disabled={watchlist.isPending} onChange={(on) => watchlist.mutate(on)} /></label>
          {extraLinked}
          {importEl}
        </>
      }
      signedOutContent={<>{state === "refused" && <p className="settings-expand-text">{t("settings.services.list.refusedPrefix", { service: title })}</p>}{signInEl}</>}
      footer={footer}
      {...props}
    />
  );
}

function ArtworkRow(props: Expandable) {
  const t = useT();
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
    <ExpandRow data-setting="tmdbKey" icon={Picture} title={t("settings.services.artwork.title")} caption={t("settings.services.artwork.caption")} value={on ? t("common.on") : t("common.off")} {...props}>
      <ServiceSwitch label={t("settings.services.artwork.useTmdb")} keyed={keyed} checked={on} disabled={false} onChange={(v) => save.mutate({ tmdbEnabled: v })} />
      <p className="settings-expand-text">{t("settings.services.artwork.keyHelp")}</p>
      <FormRow look="expand" type="password" placeholder={t("settings.services.pasteKey")} autoComplete="off" value={key} onChange={setKey} saved={data.tmdbKey ?? ""} pending={save.isPending} pendingLabel={t("settings.services.saving")} onSubmit={(k) => gate.guard(added([[k, data.tmdbKey]]), () => save.mutate({ tmdbKey: k || null }))} />
      {gate.warning}
      <h3 className="settings-subhead">{t("settings.services.artwork.localizationHeading")}</h3>
      <div className="settings-subcard settings-subcard-pad">
        <div className="settings-subrow-text">
          <span className="settings-subrow-title">{t("settings.services.artwork.langTitle")}</span>
          <span className="settings-subrow-caption">{t("settings.services.artwork.langCaption")}</span>
        </div>
        <FormRow look="expand" placeholder="en-US" aria-label={t("settings.services.artwork.langAria")} autoComplete="off" value={lang} onChange={setLang} saved={data.language} pending={save.isPending} pendingLabel={t("settings.services.saving")} onSubmit={(code) => save.mutate({ language: code || "en-US" })} />
      </div>
      <h3 className="settings-subhead">{t("settings.services.artwork.modulesHeading")}</h3>
      <div className="settings-subcard">
        <SubToggleRow title={t("settings.services.artwork.animeCatalogsTitle")} caption={t("settings.services.artwork.animeCatalogsCaption")} checked={on && data.tmdbAnimeCatalogs} disabled={!on} onChange={(v) => save.mutate({ tmdbAnimeCatalogs: v })} />
        {TMDB_MODULE_KEYS.map(([modKey, titleKey, captionKey]) => (
          <SubToggleRow key={modKey} title={t(titleKey)} caption={t(captionKey)} checked={on && (modules?.[modKey] ?? true)} disabled={!on} onChange={(v) => toggleModule(modKey, v)} />
        ))}
      </div>
    </ExpandRow>
  );
}

function PreviewsRow(props: Expandable) {
  const t = useT();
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
  const status = verify.isPending ? t("settings.account.security.checking") : verify.data ? t("settings.services.previews.keyAccepted") : verify.isSuccess ? t("settings.services.previews.keyRejected") : verify.isError ? t("settings.services.previews.unreachable") : null;
  const caption = hasKey ? (builtIn ? t("settings.services.previews.seekrFallback") : "Seekr") : builtIn ? t("settings.services.previews.builtIn") : "Seekr";
  const toggle = <label className="settings-expand-toggle"><span>{t("settings.services.previews.show")}</span><Switch checked={canShow && data.seekPreviews} disabled={!canShow} onChange={(on) => save.mutate({ seekPreviews: on })} /></label>;

  return (
    <ExpandRow data-setting="seekrKey" icon={Grid} title={t("settings.services.previews.title")} caption={caption} value={canShow && data.seekPreviews ? t("common.on") : t("common.off")} {...props}>
      <p className="settings-expand-text">{builtIn ? t("settings.services.previews.helpBuiltIn") : t("settings.services.previews.helpSeekrOnly")}</p>
      {phone && canShow && toggle}
      <form className="settings-expand-form" onSubmit={(e) => { e.preventDefault(); const k = key.trim(); if (k) verify.mutate(k); gate.guard(added([[k, data.seekrKey]]), () => save.mutate({ seekrKey: k || null, seekPreviews: k ? true : data.seekPreviews })); }}>
        <TextField type="password" placeholder={t("settings.services.pasteKey")} value={key} onChange={(v) => { setKey(v); verify.reset(); }} spellCheck={false} autoComplete="off" />
        <Button variant="primary" disabled={saved && !key}>{saved && key ? t("settings.services.previews.check") : t("common.save")}</Button>
      </form>
      {gate.warning}
      {status && <p className={`settings-expand-text${(verify.isSuccess && !verify.data) || verify.isError ? " settings-error" : ""}`}>{status}</p>}
      {!phone && toggle}
    </ExpandRow>
  );
}
