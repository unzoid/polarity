import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import tmdbLogo from "../../assets/tmdb-short.svg";
import { Download, Feedback, Info, Lock, Reset, Trash } from "../../components/icons";
import { ActionRow, Card, ExpandRow, LinkRow, PickRow, RowText, ToggleRow, useExpanded, type Expandable } from "../../components/settings/rows";
import { SettingRow } from "../../components/settings/SettingRow";
import { PhoneConfirmRow } from "../../components/shared/settingsShared";
import { Button } from "../../components/ui/Button";
import { ReleaseNotes } from "../../components/Updates";
import { api } from "../../lib/api";
import { errorMessage } from "../../lib/errors";
import { FEEDBACK_EMAIL, FEEDBACK_KINDS, feedbackContext, feedbackUrl, type FeedbackKind } from "../../lib/feedback";
import { useT } from "../../lib/i18n";
import { formatNumber } from "../../lib/i18n/format";
import { cachedBytes, clearCached, keys } from "../../lib/net";
import { appName, appUpdates, buildChannel, buildCommit, buildLabel } from "../../lib/platform";
import { forgetTracks, rememberedSources } from "../../lib/playback";
import { CREDITS, PRIVACY_URL, TERMS_URL, TMDB_NOTICE } from "../../lib/settings/catalog";
import { useFormFactor } from "../../lib/ui";
import { appVersion, checkForUpdates, devBuilds, downloadUpdate, installDevBuild, installUpdate, releaseUrl, setDevUpdatesPaused, useDevUpdatesPaused, useUpdate } from "../../lib/updater";

const FEEDBACK_LABEL_KEYS = {
  bug: "settings.about.feedback.bug",
  playback: "settings.about.feedback.playback",
  look: "settings.about.feedback.look",
  idea: "settings.about.feedback.idea",
} as const satisfies Record<FeedbackKind, string>;

export function AboutPage() {
  const t = useT();
  const s = useUpdate();
  const expand = useExpanded();
  const { data: version } = useQuery({ queryKey: keys.appVersion, queryFn: appVersion, staleTime: Infinity });
  const paused = useDevUpdatesPaused();
  const updates = buildChannel !== "local";
  const dev = buildChannel === "dev" && appUpdates.canUpdate;

  const status =
    s.phase === "checking" ? t("settings.about.update.checking")
    : s.phase === "current" ? t("settings.about.update.current")
    : s.phase === "available" ? t("settings.about.update.available", { name: s.name })
    : s.phase === "downloading" ? (s.progress == null ? t("settings.about.update.downloading", { name: s.name }) : t("settings.about.update.downloadingPct", { name: s.name, percent: Math.round(s.progress * 100) }))
    : s.phase === "ready" ? t("settings.about.update.ready", { name: s.name })
    : s.phase === "installing" ? t("settings.about.update.installing", { name: s.name })
    : s.phase === "error" ? s.message : undefined;

  return (
    <>
      <Card title={appName}>
        <PickRow data-setting="version" title={t("settings.about.versionTitle")} caption={updates ? status : t("settings.about.localBuild")}>
          <span className="settings-row-value settings-version">{version ? buildLabel(buildChannel, version) : "…"}</span>
        </PickRow>
        {buildChannel === "release" && <PickRow title={t("settings.about.commit")}><span className="settings-row-value settings-version">{buildCommit}</span></PickRow>}
        {updates && (
          <div className="settings-row" data-setting="softwareUpdate">
            <RowText title={t("settings.about.update.title")} />
            <div className="settings-expand-actions">
              {s.phase === "available" ? <Button variant="primary" onClick={() => void downloadUpdate()}><Download size={15} /> {t("settings.about.update.downloadBtn", { version: s.version })}</Button>
                : s.phase === "ready" ? <Button variant="primary" onClick={() => void installUpdate()}><Reset size={15} /> {t("settings.about.update.restartBtn")}</Button>
                : <Button disabled={s.phase === "checking" || s.phase === "downloading" || s.phase === "installing"} onClick={() => void checkForUpdates()}>{t("settings.about.update.checkBtn")}</Button>}
            </div>
          </div>
        )}
        {updates && <SettingRow id="autoDownloadUpdates" onChanged={(v) => { if (v && s.phase === "available") void downloadUpdate(); }} />}
        {dev && <ToggleRow title="Pause updates" checked={paused} onChange={setDevUpdatesPaused} />}
        {"notes" in s && s.notes && <ExpandRow icon={Info} title={t("settings.about.update.whatsNew", { version: s.version })} {...expand("notes")}><div className="whats-new"><ReleaseNotes text={s.notes} /></div></ExpandRow>}
        {dev && <DevBuildsRow current={version} {...expand("builds")} />}
        <LinkRow data-setting="releaseNotes" icon={Info} title={dev ? "Dev build notes" : t("settings.about.releaseNotes")} onClick={() => void api.openExternal(releaseUrl())} />
      </Card>
      <Card title={t("settings.about.feedback.heading")} footer={t("settings.about.feedback.footer", { email: FEEDBACK_EMAIL })}>
        {FEEDBACK_KINDS.map((k) => <LinkRow key={k.id} icon={Feedback} title={t(FEEDBACK_LABEL_KEYS[k.id])} onClick={() => void api.openExternal(feedbackUrl(k.id, feedbackContext(version)))} />)}
      </Card>
      <CacheCard />
      <Card title={t("settings.about.creditsHeading")} footer={<span className="settings-credits-tmdb-block">{TMDB_NOTICE}<img className="settings-credits-tmdb" src={tmdbLogo} alt="TMDB" draggable={false} /></span>}>
        <ExpandRow data-setting="credits" icon={Info} title={t("settings.about.dataSources")} {...expand("credits")}>
          <ul className="settings-credits">
            {CREDITS.map((c) => (
              <li key={c.name}>
                {c.url ? <button className="settings-credit-name" onClick={() => void api.openExternal(c.url!)}>{c.name}</button> : <span className="settings-credit-name">{c.name}</span>}
                <span className="settings-expand-text">{c.use}</span>
              </li>
            ))}
          </ul>
        </ExpandRow>
        <LinkRow data-setting="privacyPolicy" icon={Lock} title={t("settings.about.privacyPolicy")} onClick={() => void api.openExternal(PRIVACY_URL)} />
        <LinkRow data-setting="termsOfUse" icon={Info} title={t("settings.about.termsOfUse")} onClick={() => void api.openExternal(TERMS_URL)} />
      </Card>
    </>
  );
}

function DevBuildsRow({ current, ...props }: Expandable & { current?: string }) {
  const s = useUpdate();
  const { data, error, isPending } = useQuery({ queryKey: keys.devBuilds, queryFn: devBuilds, enabled: props.open, staleTime: 60_000 });
  const busy = s.phase === "downloading" || s.phase === "installing";
  return (
    <ExpandRow icon={Reset} title="Earlier builds" {...props}>
      {isPending ? <p className="settings-expand-text">Loading the kept builds…</p> : error ? <p className="settings-error">{errorMessage(error)}</p> : (
        <ul className="settings-credits">
          {data.map((b) => (
            <li key={b.build}>
              <span className="settings-credit-name">{buildLabel("dev", b.version, b.commit)}</span>
              <span className="settings-expand-text">{[b.date.slice(0, 10), b.title].filter(Boolean).join(" · ")}</span>
              {b.version === current ? <span className="settings-expand-text">This build</span> : <span className="settings-expand-actions"><Button disabled={busy} onClick={() => void installDevBuild(b.build)}><Download size={15} /> Install this build</Button></span>}
            </li>
          ))}
        </ul>
      )}
    </ExpandRow>
  );
}

function CacheCard() {
  const t = useT();
  const qc = useQueryClient();
  const phone = useFormFactor().form === "phone";
  const [confirmOpen, setConfirmOpen] = useState(false);
  const { data } = useQuery({ queryKey: keys.animeCache, queryFn: api.animeCache, staleTime: 30_000 });
  const [kept, setKept] = useState(cachedBytes);
  const [sources, setSources] = useState(rememberedSources);
  const clear = useMutation({
    mutationFn: async () => { clearCached(); setKept(0); await api.animeCacheClear(); },
    onSuccess: () => { setConfirmOpen(false); void qc.invalidateQueries({ queryKey: keys.animeCache }); void qc.removeQueries({ queryKey: keys.anime.episodeFlagsAll }); },
  });
  const bytes = data && data.bytes + kept;
  const size = bytes === undefined
    ? "…"
    : !bytes
      ? t("settings.about.cache.empty")
      : bytes >= 1e6
        ? t("settings.about.cache.mb", { size: formatNumber(bytes / 1e6, { minimumFractionDigits: 1, maximumFractionDigits: 1 }) })
        : t("settings.about.cache.kb", { size: formatNumber(Math.max(1, Math.round(bytes / 1000))) });
  const forget = () => { forgetTracks(); setSources(0); };
  const tracksLabel = sources ? t("settings.about.cache.sourceCount", { count: sources }) : phone ? t("settings.about.cache.empty") : t("settings.about.cache.emptyLower");
  return (
    <Card title={t("settings.about.cache.heading")} footer={data ? data.path : undefined}>
      {phone ? (
        <>
          <PhoneConfirmRow data-setting="animeCache" title={t("settings.about.cache.clearAnimeTitle")} value={size} disabled={!bytes} open={confirmOpen} onOpenChange={setConfirmOpen} trayTitle={t("settings.about.cache.clearCacheBtn")} description={t("settings.about.cache.clearAnimeDesc", { size })} confirmLabel={clear.isPending ? t("settings.about.cache.clearing") : t("settings.about.cache.clearCacheBtn")} pending={clear.isPending} onConfirm={() => clear.mutate()} />
          <PhoneConfirmRow data-setting="pickedTracks" title={t("settings.about.cache.clearTracksTitle")} value={tracksLabel} disabled={!sources} trayTitle={t("settings.about.cache.clearTracksTitle")} description={t("settings.about.cache.clearTracksDesc")} confirmLabel={t("settings.about.cache.clearTracksBtn")} onConfirm={forget} />
        </>
      ) : (
        <>
          <ActionRow data-setting="animeCache" title={t("settings.about.cache.animeData")} caption={size} label={t("common.clear")} glyph={<Trash size={15} />} disabled={!bytes} pending={clear.isPending} onClick={() => clear.mutate()} />
          <ActionRow data-setting="pickedTracks" title={t("settings.about.cache.pickedTracks")} caption={tracksLabel} label={t("common.clear")} glyph={<Trash size={15} />} disabled={!sources} onClick={forget} />
        </>
      )}
    </Card>
  );
}
