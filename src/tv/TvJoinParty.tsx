import { useEffect, useRef } from "react";
import { KnockNote, useJoinParty } from "../components/party/PartyUI";
import { BusyLabel } from "../components/BusyLabel";
import { WatchParty } from "../components/icons";
import { useAccount } from "../lib/account";
import { useT } from "../lib/i18n";
import { CODE_LENGTH, getParty, leaveParty, setJoinPartyOpen } from "../lib/party";
import { useBack, useFocusTrap } from "./shell";
import { TvKeyboard } from "./TvKeyboard";

export function TvJoinParty() {
  const t = useT();
  const { profile } = useAccount();
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref, !!profile);
  const close = () => setJoinPartyOpen(false);
  const cancel = () => {
    if (getParty()?.knocking) leaveParty();
    setJoinPartyOpen(false);
  };
  useBack(!!profile, cancel);
  useEffect(() => {
    if (!profile) setJoinPartyOpen(false);
  }, [profile]);
  const { code, change, submit, busy, error } = useJoinParty(profile ?? { name: t("account.guestMode"), avatar: "guest" }, close);
  if (!profile) return null;

  return (
    <div className="tv-panel tv-sources tv-name tv-join" ref={ref} tabIndex={-1} data-nav-scope role="dialog" aria-label={t("social.party.joinTitleLower")}>
      <header className="tv-sources-head">
        <h2 className="tv-heading">{t("social.party.joinTitle")}</h2>
        <p className="tv-sources-sub">{t("social.party.enterCodePrompt")}</p>
      </header>
      <div className="tv-osk tv-name-osk">
        <TvKeyboard text={code} onChange={change} onSubmit={() => submit()} placeholder={t("social.party.codeLabel")} active max={CODE_LENGTH} />
        <p className="tv-join-error" role="alert" data-shown={!!error}>{error}</p>
        <KnockNote />
        <button className="tv-pill tv-name-save" onClick={() => submit()} disabled={busy || !code} aria-busy={busy}>
          <WatchParty size={20} />
          <BusyLabel busy={busy}>{t("social.party.joinButton")}</BusyLabel>
        </button>
      </div>
    </div>
  );
}
