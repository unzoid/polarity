import { useMemo, useRef, useState } from "react";
import { Avatar } from "../components/Avatar";
import { useAccount } from "../lib/account";
import { formatFriendCode, friendRank, friends, friendStatus, joiningText, setFriendsOpen, useFriends } from "../lib/friends";
import { useT } from "../lib/i18n";
import { getParty, joinParty, leaveParty, useParty } from "../lib/party";
import { useBack, useFocusTrap } from "./shell";

export function TvFriendsPanel() {
  const t = useT();
  const state = useFriends();
  const party = useParty();
  const { profile } = useAccount();
  const [note, setNote] = useState<string | null>(null);
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  useBack(true, () => { if (getParty()?.knocking) leaveParty(); setFriendsOpen(false); });

  const friendsList = useMemo(
    () =>
      state.entries
        .filter((e) => e.state === "accepted")
        .sort((a, b) => friendRank(state.presence[a.id]) - friendRank(state.presence[b.id]) || a.name.localeCompare(b.name)),
    [state.entries, state.presence],
  );
  const requests = useMemo(
    () => state.entries.filter((e) => e.state === "pending" && e.incoming).length,
    [state.entries],
  );

  const join = (code: string, invite?: number) => {
    if (!profile || party?.code === code) return;
    setNote(null);
    joinParty(code, profile).then(
      () => {
        setNote(null);
        if (invite !== undefined) friends.dismissInvite(invite);
        setFriendsOpen(false);
      },
      (e: Error) => setNote(e.message),
    );
  };
  const status = joiningText(party) ?? note;

  return (
    <div className="tv-panel tv-sources tv-friends" ref={ref} tabIndex={-1} data-nav-scope role="dialog" aria-label={t("social.friends")}>
      <header className="tv-sources-head">
        <h2 className="tv-heading">{t("social.friends")}</h2>
        {state.settings && (
          <p className="tv-sources-sub">
            {t("social.friends.yourCode")} <strong className="tv-friends-code tabular">{formatFriendCode(state.settings.code)}</strong>
            {requests > 0 && ` · ${t("social.friends.tvPendingRequests", { count: requests })}`}
          </p>
        )}
        {status && <p className="tv-friends-status" role="status">{status}</p>}
      </header>
      {!state.settings ? (
        <p className="tv-friends-empty">{t("social.friends.tvOff")}</p>
      ) : !friendsList.length && !state.invites.length ? (
        <p className="tv-friends-empty">{t("social.friends.tvEmpty")}</p>
      ) : (
        <div className="tv-friends-list" data-nav-scroll="center">
          {state.invites.map((i) => (
            <button key={`invite-${i.id}`} className="tv-friend" data-online onClick={() => join(i.party, i.id)}>
              <Avatar id={i.avatar} className="tv-friend-face" />
              <span className="tv-friend-who"><strong>{i.name}</strong><span>{t("social.friends.tvInvitedJoin")}</span></span>
            </button>
          ))}
          {friendsList.map((f) => {
            const p = state.presence[f.id];
            return (
              <button key={f.id} className="tv-friend" data-online={!!p || undefined} aria-disabled={!p?.party || undefined} onClick={() => p?.party && join(p.party)}>
                <Avatar id={f.avatar} className="tv-friend-face" />
                <span className="tv-friend-who"><strong>{f.name}</strong><span>{friendStatus(p)}</span></span>
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}
