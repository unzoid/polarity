import { Dialog } from "@base-ui/react/dialog";
import { useEffect, useRef, useState } from "react";
import { useAccount } from "../../lib/account";
import {
  closePartySurface,
  dismissExit,
  getParty,
  leaveParty,
  partyRoute,
  setJoinPartyOpen,
  setPartyMenuOpen,
  useJoinPartyOpen,
  useParty,
  usePartyExit,
  type Member,
  type PartyMedia,
} from "../../lib/party";
import { useRouter } from "../../lib/router";
import { useTvMode } from "../../tv/tvMode";
import { Close, WatchParty } from "../icons";
import { useProfileMenuHosts } from "../profileSheetHost";
import { setPartyLinkConfirmer, usePartySurface } from "../shared/party";
import { Button, iconButtonClass } from "../ui/Button";
import { DiscordJoin } from "./DiscordJoin";
import { LinkConfirm } from "./LinkConfirm";
import { JoinForm, LinkForm, PartyNotes } from "./PartyUI";
import { TogetherOffer } from "./TogetherOffer";

export function PartyHost() {
  const party = useParty();
  const { current, navigate, replace } = useRouter();
  const videoId = party?.playback?.media.videoId;
  const [asking, setAsking] = useState<{ media: PartyMedia; from?: Member } | null>(null);
  const inPlayer = current.name === "player";

  const go = (m: PartyMedia) => {
    if (inPlayer && current.videoId === m.videoId) return;
    (inPlayer ? replace : navigate)(partyRoute(m));
  };

  const followed = useRef<string | null>(null);
  useEffect(() => {
    const m = party?.playback?.media;
    if (!m || party.knocking) {
      followed.current = null;
      return setAsking(null);
    }
    if (followed.current === m.videoId) return;
    followed.current = m.videoId;
    setAsking(null);
    const by = party?.playback?.by;
    if (m.url && by !== party?.me) setAsking({ media: m, from: party?.members.find((x) => x.id === by) });
    else go(m);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [videoId, party?.knocking]);

  const open = useJoinPartyOpen();
  const exit = usePartyExit();
  const tv = useTvMode();
  const { profile } = useAccount();
  const inSheet = useProfileMenuHosts();

  useEffect(() => {
    if (!inPlayer) return;
    setJoinPartyOpen(false);
    setPartyMenuOpen(false);
    closePartySurface("friends");
  }, [inPlayer]);
  useEffect(() => setPartyLinkConfirmer((req) => setAsking(req)), []);
  usePartySurface("link", !!asking);
  usePartySurface("over", !!exit);

  return (
    <>
      {asking && (
        <LinkConfirm
          url={asking.media.url!}
          from={asking.from?.name}
          onPlay={() => (setAsking(null), go(asking.media))}
          onLater={() => setAsking(null)}
        />
      )}
      <DiscordJoin />
      <TogetherOffer />
      {party && !inPlayer && <div className="party-float"><PartyNotes party={party} /></div>}
      <Dialog.Root
        open={open && !!profile && !tv && !inSheet}
        onOpenChange={(o) => !o && (getParty()?.knocking && leaveParty(), setJoinPartyOpen(false))}
      >
        <Dialog.Portal>
          <Dialog.Backdrop className="party-dialog-scrim" />
          <Dialog.Popup className="party-dialog">
            <div className="party-dialog-icon" aria-hidden><WatchParty size={22} /></div>
            <Dialog.Title className="party-dialog-title">Join a Watch Party</Dialog.Title>
            <Dialog.Description className="party-dialog-text">Enter the code a friend shared with you.</Dialog.Description>
            {profile && (
              <>
                <JoinForm me={profile} onJoined={() => setJoinPartyOpen(false)} />
                <div className="party-or" aria-hidden><span>or watch a link together</span></div>
                <LinkForm me={profile} onDone={() => setJoinPartyOpen(false)} />
              </>
            )}
            <Dialog.Close className={iconButtonClass("party")} aria-label="Close"><Close size={18} /></Dialog.Close>
          </Dialog.Popup>
        </Dialog.Portal>
      </Dialog.Root>
      <Dialog.Root open={!!exit} onOpenChange={(o) => !o && dismissExit()}>
        <Dialog.Portal>
          <Dialog.Backdrop className="party-dialog-scrim" />
          <Dialog.Popup className="party-dialog">
            <div className="party-dialog-icon" aria-hidden><WatchParty size={22} /></div>
            <Dialog.Title className="party-dialog-title">Watch party over</Dialog.Title>
            <Dialog.Description className="party-dialog-text">{exit?.text}</Dialog.Description>
            <Dialog.Close render={<Button variant="primary" className="party-dialog-ok" autoFocus />}>OK</Dialog.Close>
          </Dialog.Popup>
        </Dialog.Portal>
      </Dialog.Root>
    </>
  );
}
