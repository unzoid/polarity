import { Suspense, useEffect, useRef, useState } from "react";
import { useAccount } from "../../lib/account";
import { errorMessage } from "../../lib/errors";
import { friends, setFriendsOpen, useFriends, useFriendsOpen, useWatching } from "../../lib/friends";
import { useT } from "../../lib/i18n";
import { getParty, joinParty, leaveParty, useParty, usePartySurface } from "../../lib/party";
import { lazyNamed, usePresence } from "../../lib/ui";
import { useTvMode } from "../../tv/tvMode";
import { Avatar } from "../Avatar";
import { Close } from "../icons";
import { Button, IconButton } from "../ui/Button";
import { TOAST_OUT_MS, Toast } from "../ui/Toast";

const FriendsPanel = lazyNamed(() => import("./FriendsPanel"), "FriendsPanel");

export function FriendsHost() {
  const { status, profile } = useAccount();
  const id = status === "ready" ? (profile?.id ?? null) : null;
  useEffect(() => friends.start(id), [id]);
  useEffect(() => () => friends.start(null), []);

  const party = useParty();
  const code = party && !party.knocking && party.status === "live" ? party.code : null;
  const watching = useWatching();
  useEffect(() => friends.setShown({ party: code, watching }), [code, watching]);

  const tv = useTvMode();
  const open = useFriendsOpen();
  const [everOpened, setEverOpened] = useState(open);
  if (open && !everOpened) setEverOpened(true);
  return (
    <>
      {!tv && everOpened && (
        <Suspense fallback={null}>
          <FriendsPanel />
        </Suspense>
      )}
      <InviteToast tv={tv} />
    </>
  );
}

function InviteToast({ tv }: { tv: boolean }) {
  const t = useT();
  const { invites, presence } = useFriends();
  const { profile } = useAccount();
  const surface = usePartySurface();
  const invite = invites.at(-1) ?? null;
  const { shown, leaving } = usePresence(surface ? null : invite, TOAST_OUT_MS);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const tokenSeq = useRef(0);
  const attemptRef = useRef<{ token: number; inviteId: number; party: string } | null>(null);

  useEffect(() => {
    const active = attemptRef.current;
    if (active && active.inviteId !== invite?.id) {
      attemptRef.current = null;
      const p = getParty();
      if (p?.knocking && p.code === active.party) leaveParty();
    }
    setError(null);
    setBusy(false);
  }, [invite?.id]);

  useEffect(() => () => {
    const active = attemptRef.current;
    attemptRef.current = null;
    if (active) {
      const p = getParty();
      if (p?.knocking && p.code === active.party) leaveParty();
    }
  }, []);

  if (!shown) return null;
  const watchingTitle = presence[shown.from]?.watching?.title;
  const join = () => {
    if (!profile || busy || attemptRef.current) return;
    const token = ++tokenSeq.current;
    const targetId = shown.id;
    const targetParty = shown.party;
    attemptRef.current = { token, inviteId: targetId, party: targetParty };
    setBusy(true);
    setError(null);
    joinParty(targetParty, profile).then(
      () => {
        if (attemptRef.current?.token !== token) return;
        attemptRef.current = null;
        friends.dismissInvite(targetId);
        setFriendsOpen(false);
      },
      (e: unknown) => {
        if (attemptRef.current?.token !== token) return;
        attemptRef.current = null;
        setBusy(false);
        setError(errorMessage(e));
      },
    );
  };
  const dismiss = () => {
    const active = attemptRef.current;
    if (active && active.inviteId === shown.id) {
      attemptRef.current = null;
      const p = getParty();
      if (p?.knocking && p.code === active.party) leaveParty();
    }
    setBusy(false);
    setError(null);
    friends.dismissInvite(shown.id);
  };
  return (
    <Toast
      variant={tv ? "tv" : undefined}
      icon={<Avatar id={shown.avatar} className="toast-icon friends-toast-face" />}
      actions={
        !tv && (
          <>
            <Button size="sm" variant="primary" className="toast-action" busy={busy} disabled={busy} onClick={join}>{t("social.party.joinButton")}</Button>
            <IconButton label={t("common.dismiss")} onClick={dismiss}>
              <Close size={18} />
            </IconButton>
          </>
        )
      }
      leaving={leaving}
      className="friends-toast"
      data-kind="friend-invite"
    >
      <strong>{watchingTitle ? t("social.friends.invitedToWatch", { name: shown.name, title: watchingTitle }) : t("social.friends.invitedToParty", { name: shown.name })}</strong>
      <span>{error ?? (tv ? t("social.friends.inviteToastTvSub") : t("social.friends.inviteToastSub"))}</span>
    </Toast>
  );
}
