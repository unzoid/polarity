import { Suspense, useEffect, useState } from "react";
import { useAccount } from "../../lib/account";
import { errorMessage } from "../../lib/errors";
import { friends, setFriendsOpen, useFriends, useFriendsOpen, useWatching } from "../../lib/friends";
import { joinParty, useParty, usePartySurface } from "../../lib/party";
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
  const { invites, presence } = useFriends();
  const { profile } = useAccount();
  const surface = usePartySurface();
  const invite = invites.at(-1) ?? null;
  const { shown, leaving } = usePresence(surface ? null : invite, TOAST_OUT_MS);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => { setError(null); setBusy(false); }, [invite?.id]);
  if (!shown) return null;
  const watchingTitle = presence[shown.from]?.watching?.title;
  const join = () => {
    if (!profile || busy) return;
    setBusy(true);
    setError(null);
    joinParty(shown.party, profile).then(
      () => { friends.dismissInvite(shown.id); setFriendsOpen(false); },
      (e: unknown) => { setBusy(false); setError(errorMessage(e)); },
    );
  };
  return (
    <Toast
      variant={tv ? "tv" : undefined}
      icon={<Avatar id={shown.avatar} className="toast-icon friends-toast-face" />}
      actions={
        !tv && (
          <>
            <Button size="sm" variant="primary" className="toast-action" busy={busy} disabled={busy} onClick={join}>Join</Button>
            <IconButton label="Dismiss" onClick={() => friends.dismissInvite(shown.id)}>
              <Close size={18} />
            </IconButton>
          </>
        )
      }
      leaving={leaving}
      className="friends-toast"
      data-kind="friend-invite"
    >
      <strong>{watchingTitle ? `${shown.name} invited you to watch ${watchingTitle}` : `${shown.name} invited you to a watch party`}</strong>
      <span>{error ?? (tv ? "Join from Friends in the menu." : "Join to watch together.")}</span>
    </Toast>
  );
}
