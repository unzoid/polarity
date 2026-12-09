import { useEffect, useRef, useState } from "react";
import { hasTvCode, offerTvCode, takeTvCode, useAccount } from "../lib/account";
import { anilistForMal } from "../lib/anime";
import { api } from "../lib/api";
import { offerAddon, openStremioLink, parseDeepLink, showLinkNote, titleRoute } from "../lib/deepLink";
import { useT } from "../lib/i18n";
import { joinFromLink, offerTogether } from "../lib/party";
import { onDeepLinks, setStremioLinks } from "../lib/platform";
import { useNavigation } from "../lib/router";
import { getPrefs, openSettings } from "../lib/settings";
import { useLayer } from "../lib/ui";
import { StremioLinks } from "./StremioLinks";
import { Button } from "./ui/Button";

const lookups = { imdbForTmdb: api.imdbForTmdb, anilistForMal: (id: number) => anilistForMal(id) };
let registrationChecked = false;

export function DeepLinks({ tv }: { tv: boolean }) {
  const { navigate, tab } = useNavigation();
  const account = useAccount();
  const [problem, setProblem] = useState<string | null>(null);
  const profile = account.enabled && account.status !== "guest" ? account.profile : null;
  const me = profile ? { name: profile.name, avatar: profile.avatar } : null;
  const now = useRef({ account, tv, me });
  now.current = { account, tv, me };
  const showTvSignIn = () => (now.current.tv ? tab({ name: "settings", page: "account" }) : openSettings("account"));

  useEffect(() => {
    if (!hasTvCode()) return;
    if (account.status === "ready") showTvSignIn();
    else if (account.status === "guest") takeTvCode();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [account.status]);

  useEffect(() => {
    let stop: (() => void) | null = null;
    let gone = false;
    let latest = 0;
    void onDeepLinks((raw) => {
      const opened = openStremioLink(raw, {
        enabled: getPrefs().stremioLinks,
        openTitle: (type, id, episode) => navigate({ name: "detail", type, id, episode }),
        home: (note) => (tab({ name: "home" }), showLinkNote(note)),
        offerAddon: (url) => offerAddon(url, { preview: api.previewAddon, install: api.installAddon }),
      });
      if (opened) return;
      const link = parseDeepLink(raw);
      if (!link) return;
      if (link.kind === "party") return joinFromLink(link.token, now.current.me);
      if (link.kind === "together") return offerTogether(link, now.current.me);
      if (link.kind === "tv-sign-in") {
        const { account: acc } = now.current;
        if (!acc.enabled) return;
        offerTvCode(link.code);
        return acc.status === "guest" ? acc.showSignIn() : showTvSignIn();
      }
      const n = ++latest;
      void titleRoute(link, lookups).then((to) => {
        if (gone || n !== latest) return;
        if (typeof to === "string") setProblem(to);
        else navigate(to);
      });
    }, () => gone).then((un) => (gone ? un() : (stop = un)));
    return () => {
      gone = true;
      stop?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [navigate, tab]);

  useEffect(() => {
    if (registrationChecked) return;
    registrationChecked = true;
    void setStremioLinks(getPrefs().stremioLinks).catch(() => {});
  }, []);

  return (
    <>
      <StremioLinks tv={tv} />
      {problem && <LinkProblem text={problem} onClose={() => setProblem(null)} />}
    </>
  );
}

function LinkProblem({ text, onClose }: { text: string; onClose: () => void }) {
  const t = useT();
  const root = useRef<HTMLDivElement>(null);
  useLayer(root, true, onClose);
  return (
    <div className="party-link-confirm" role="alertdialog" aria-modal="true" aria-labelledby="deep-link-problem" ref={root} tabIndex={-1} data-layer data-nav-scope>
      <div className="party-link-card">
        <h2 id="deep-link-problem" className="t-title2">{t("errors.couldntOpenTitle")}</h2>
        <p className="t-callout" data-testid="deep-link-problem">{text}</p>
        <div className="player-status-actions">
          <Button variant="primary" onClick={onClose} autoFocus>{t("common.ok")}</Button>
        </div>
      </div>
    </div>
  );
}
