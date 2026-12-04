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
import { FEEDBACK_EMAIL, FEEDBACK_KINDS, feedbackContext, feedbackUrl } from "../../lib/feedback";
import { cachedBytes, clearCached, keys } from "../../lib/net";
import { appName, appUpdates, buildChannel, buildCommit, buildLabel } from "../../lib/platform";
import { forgetTracks, rememberedSources } from "../../lib/playback";
import { CREDITS, PRIVACY_URL, TERMS_URL, TMDB_NOTICE } from "../../lib/settings/catalog";
import { useFormFactor } from "../../lib/ui";
import { appVersion, checkForUpdates, devBuilds, downloadUpdate, installDevBuild, installUpdate, releaseUrl, setDevUpdatesPaused, useDevUpdatesPaused, useUpdate } from "../../lib/updater";

export function AboutPage() {
  const s = useUpdate();
  const expand = useExpanded();
  const { data: version } = useQuery({ queryKey: keys.appVersion, queryFn: appVersion, staleTime: Infinity });
  const paused = useDevUpdatesPaused();
  const updates = buildChannel !== "local";
  const dev = buildChannel === "dev" && appUpdates.canUpdate;

  const status =
    s.phase === "checking" ? "Checking…" : s.phase === "current" ? "You're on the latest version"
    : s.phase === "available" ? `${s.name} is available`
    : s.phase === "downloading" ? `Downloading ${s.name}${s.progress == null ? "…" : ` · ${Math.round(s.progress * 100)}%`}`
    : s.phase === "ready" ? `${s.name} is downloaded. Restart to finish.` : s.phase === "installing" ? `Installing ${s.name}…`
    : s.phase === "error" ? s.message : undefined;

  return (
    <>
      <Card title={appName}>
        <PickRow title="Version" caption={updates ? status : "Local build"}>
          <span className="settings-row-value settings-version">{version ? buildLabel(buildChannel, version) : "…"}</span>
        </PickRow>
        {buildChannel === "release" && <PickRow title="Commit"><span className="settings-row-value settings-version">{buildCommit}</span></PickRow>}
        {updates && (
          <div className="settings-row">
            <RowText title="Software update" />
            <div className="settings-expand-actions">
              {s.phase === "available" ? <Button variant="primary" onClick={() => void downloadUpdate()}><Download size={15} /> Download {s.version}</Button>
                : s.phase === "ready" ? <Button variant="primary" onClick={() => void installUpdate()}><Reset size={15} /> Restart to Update</Button>
                : <Button disabled={s.phase === "checking" || s.phase === "downloading" || s.phase === "installing"} onClick={() => void checkForUpdates()}>Check for Updates</Button>}
            </div>
          </div>
        )}
        {updates && <SettingRow id="autoDownloadUpdates" onChanged={(v) => { if (v && s.phase === "available") void downloadUpdate(); }} />}
        {dev && <ToggleRow title="Pause updates" checked={paused} onChange={setDevUpdatesPaused} />}
        {"notes" in s && s.notes && <ExpandRow icon={Info} title={`What's new in ${s.version}`} {...expand("notes")}><div className="whats-new"><ReleaseNotes text={s.notes} /></div></ExpandRow>}
        {dev && <DevBuildsRow current={version} {...expand("builds")} />}
        <LinkRow icon={Info} title={dev ? "Dev build notes" : "Release notes"} onClick={() => void api.openExternal(releaseUrl())} />
      </Card>
      <Card title="Send Feedback" footer={`No GitHub account? Write to ${FEEDBACK_EMAIL}.`}>
        {FEEDBACK_KINDS.map((k) => <LinkRow key={k.id} icon={Feedback} title={k.label} onClick={() => void api.openExternal(feedbackUrl(k.id, feedbackContext(version)))} />)}
      </Card>
      <CacheCard />
      <Card title="Credits" footer={<span className="settings-credits-tmdb-block">{TMDB_NOTICE}<img className="settings-credits-tmdb" src={tmdbLogo} alt="TMDB" draggable={false} /></span>}>
        <ExpandRow icon={Info} title="Data sources" {...expand("credits")}>
          <ul className="settings-credits">
            {CREDITS.map((c) => (
              <li key={c.name}>
                {c.url ? <button className="settings-credit-name" onClick={() => void api.openExternal(c.url!)}>{c.name}</button> : <span className="settings-credit-name">{c.name}</span>}
                <span className="settings-expand-text">{c.use}</span>
              </li>
            ))}
          </ul>
        </ExpandRow>
        <LinkRow icon={Lock} title="Privacy Policy" onClick={() => void api.openExternal(PRIVACY_URL)} />
        <LinkRow icon={Info} title="Terms of Use" onClick={() => void api.openExternal(TERMS_URL)} />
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
  const size = bytes === undefined ? "…" : !bytes ? "Empty" : bytes >= 1e6 ? `${(bytes / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1000))} KB`;
  const forget = () => { forgetTracks(); setSources(0); };
  const tracksLabel = sources === 1 ? "1 source" : sources ? `${sources} sources` : phone ? "Empty" : "empty";
  return (
    <Card title="Cache" footer={data ? data.path : undefined}>
      {phone ? (
        <>
          <PhoneConfirmRow setting="animeCache" title="Clear Anime Cache" value={size} disabled={!bytes} open={confirmOpen} onOpenChange={setConfirmOpen} trayTitle="Clear Cache" description={`Clearing this cache wipes ${size} of locally stored anime metadata and shelves. Polarity will re-fetch it as needed.`} confirmLabel={clear.isPending ? "Clearing…" : "Clear Cache"} pending={clear.isPending} onConfirm={() => clear.mutate()} />
          <PhoneConfirmRow setting="pickedTracks" title="Clear Picked Tracks" value={tracksLabel} disabled={!sources} trayTitle="Clear Picked Tracks" description="Forgets remembered audio tracks, subtitle choices, and subtitle timing saved per source on this device." confirmLabel="Clear Tracks" onConfirm={forget} />
        </>
      ) : (
        <>
          <ActionRow title="Anime data" caption={size} label="Clear" glyph={<Trash size={15} />} disabled={!bytes} pending={clear.isPending} onClick={() => clear.mutate()} />
          <ActionRow title="Picked tracks" caption={tracksLabel} label="Clear" glyph={<Trash size={15} />} disabled={!sources} onClick={forget} />
        </>
      )}
    </Card>
  );
}
