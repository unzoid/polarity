import "./deskParty.css";
import { memo, type ReactNode } from "react";
import { Check, Copy, FileText, LogOut, Play, Power, RefreshCw, Share, Users } from "lucide-react";
import { PartyInviteFriends } from "../components/party/PartyMenu";
import { PartyMembers, roomTrouble, useInviteCopy } from "../components/party/PartyUI";
import { PartyChatPanel, PartyCodeField, PartyLinkField, PartySwitchRow, ruleRows, shareInvite, useConfirmEndParty, useCopyPartyLog, usePartyStreamNav } from "../components/shared/party";
import { leaveParty, setQuiet, syncEveryone, syncNow, type Member, type PartyState } from "../lib/party";
import { nativeDialogsAvailable } from "../lib/platform";

type Me = Pick<Member, "name" | "avatar">;

/**
 * The desk player's Watch Party drawer, in the player sheets' own language (Audio & Subtitles, Episodes, Sources):
 * plain rows on the sheet, bold white headings, hairlines between sections, one white pill for the main action.
 * The party itself is lib/party's; the classic player and TV mode keep their panes (PartyRoomPane, PartyStart).
 */
export const DeskPartyPanel = memo(function DeskPartyPanel({
  party,
  me,
  onStart,
  link,
  onClose,
}: {
  party: PartyState | null;
  me: Me;
  /** Starts a party on what's playing; left out for a file on this device, which a party can't follow (#204). */
  onStart?: () => void;
  /** Watch a Link's form (#136, #201). */
  link: boolean;
  onClose: () => void;
}) {
  return party ? <Room party={party} me={me} link={link} onClose={onClose} /> : <Start me={me} onStart={onStart} link={link} onClose={onClose} />;
});

function Start({ me, onStart, link, onClose }: { me: Me; onStart?: () => void; link: boolean; onClose: () => void }) {
  return (
    <div className="dk-pp">
      <section className="dk-pp-sec dk-pp-intro">
        <p className="dk-pp-lede">
          {onStart
            ? "Everyone plays from their own sources. Pausing, seeking and changing episodes happen for the whole room."
            : "This file is on your device, so a party can't follow it: everyone would need the same file on theirs."}
        </p>
        {onStart && <button type="button" className="dk-pp-primary" onClick={onStart}>Start a Watch Party</button>}
      </section>
      <section className="dk-pp-sec">
        <h3 className="dk-pp-heading">Join with a code</h3>
        <PartyCodeField me={me} variant="desk" />
      </section>
      {link && (
        <section className="dk-pp-sec">
          <h3 className="dk-pp-heading">Watch a link</h3>
          <PartyLinkField me={me} onDone={onClose} variant="desk" />
        </section>
      )}
    </div>
  );
}

function Room({ party, me, link, onClose }: { party: PartyState; me: Me; link: boolean; onClose: () => void }) {
  const host = party.hostId === party.me;
  const { media, onRoomVideo, go } = usePartyStreamNav(party, onClose);
  const { copied, copy } = useCopyPartyLog();
  const end = useConfirmEndParty();

  return (
    <div className="dk-pp">
      <Invite party={party} />
      <section className="dk-pp-sec" aria-label="Members">
        <h3 className="dk-pp-heading">Watching <span className="dk-pp-count tabular">{party.members.length}</span></h3>
        <div className="dk-pp-members"><PartyMembers party={party} /></div>
      </section>
      {!party.knocking && (
        <section className="dk-pp-sec" aria-label="Reactions and chat">
          <h3 className="dk-pp-heading">Chat</h3>
          <PartyChatPanel party={party} variant="desk" />
        </section>
      )}
      <section className="dk-pp-sec dk-pp-rows" aria-label="Playback">
        {media && (onRoomVideo ? <Row icon={<RefreshCw />} label="Sync now" detail="Catch up with the room" onClick={syncNow} /> : <Row icon={<Play />} label="Go to the current stream" detail={media.label} onClick={go} />)}
        {host && party.playback && <Row icon={<Users />} label="Sync everyone" detail="Bring everyone to where you are" onClick={() => syncEveryone()} />}
        <Row icon={<LogOut />} label="Leave party" onClick={leaveParty} />
      </section>
      <section className="dk-pp-sec" aria-label="Room settings">
        <h3 className="dk-pp-heading">{host ? "Room settings" : "Sound"}</h3>
        <PartySwitchRow desk label="Mute party sounds" caption="No chimes or join and leave notices" checked={party.quiet} onChange={setQuiet} />
        {host && ruleRows(party.rules).map((r) => <PartySwitchRow key={r.label} desk label={r.label} caption={r.caption} checked={r.checked} onChange={r.set} />)}
      </section>
      {link && (
        <section className="dk-pp-sec">
          <h3 className="dk-pp-heading">Watch a link</h3>
          <PartyLinkField me={me} onDone={onClose} variant="desk" />
        </section>
      )}
      <section className="dk-pp-sec dk-pp-rows dk-pp-quiet">
        <Row icon={<FileText />} label={copied === "yes" ? "Copied" : copied === "no" ? "Couldn't copy" : "Copy party log"} onClick={() => void copy()} />
        {host && (
          <span aria-live="polite">
            <Row icon={<Power />} tone="danger" label={end.confirm ? "End for everyone?" : "End party"} detail={end.confirm ? "Press again to end it" : undefined} onClick={end.press} />
          </span>
        )}
      </section>
    </div>
  );
}

function Invite({ party }: { party: PartyState }) {
  const { invite, copied, copy } = useInviteCopy(party);
  const trouble = roomTrouble(party);
  return (
    <section className="dk-pp-sec dk-pp-invite" aria-label="Invite">
      <span className="dk-pp-label">Party code</span>
      <div className="dk-pp-code-row">
        <span className="dk-pp-code tabular" aria-label={`Party code ${party.code.split("").join(" ")}`}>{party.code}</span>
        {nativeDialogsAvailable ? (
          <button type="button" className="dk-pp-pill" autoFocus onClick={(e) => shareInvite(invite, e.currentTarget)}><Share aria-hidden /> Share invite</button>
        ) : (
          <button type="button" className="dk-pp-pill" data-copied={copied || undefined} autoFocus onClick={copy}>
            <span className="dk-pp-swap" data-shown={!copied}><Copy aria-hidden /> Copy invite</span>
            <span className="dk-pp-swap" data-shown={copied} aria-hidden={!copied}><Check aria-hidden /> Copied</span>
          </button>
        )}
      </div>
      <p className="dk-pp-note" data-trouble={!!trouble || undefined}>{trouble ?? "Friends join from their profile menu with this code."}</p>
      <div className="dk-pp-friends"><PartyInviteFriends party={party} /></div>
    </section>
  );
}

const Row = ({ icon, label, detail, onClick, tone }: { icon: ReactNode; label: ReactNode; detail?: ReactNode; onClick: () => void; tone?: "danger" }) => (
  <button type="button" className="dk-pp-row" data-tone={tone} onClick={onClick}>
    <span className="dk-pp-row-icon" aria-hidden>{icon}</span>
    <span className="dk-pp-row-text">
      <span className="dk-pp-row-label">{label}</span>
      {detail && <span className="dk-pp-row-detail">{detail}</span>}
    </span>
  </button>
);
