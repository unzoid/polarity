import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  admit,
  behind,
  CODE_LENGTH,
  checkLink,
  deny,
  joinParty,
  kick,
  leaveParty,
  makeHost,
  memberStatus,
  normalizeCode,
  useParty,
  watchLink,
  type Member,
  type PartyState,
} from "../../lib/party";
import { nativeDialogsAvailable } from "../../lib/platform";
import { ease, usePresence } from "../../lib/ui";
import { Avatar } from "../Avatar";
import { Check, Copy, Minus, More, Share, Star, WatchParty } from "../icons";
import { PartyCodeField, PartyLinkField, shareInvite } from "../shared/party";
import { Spinner } from "../Spinner";
import { SwapIcon } from "../SwapIcon";
import { Button, iconButtonClass } from "../ui/Button";
import { MenuItem, MenuPopup, MenuRoot, MenuTrigger } from "../ui/Menu";
import { Tip } from "../ui/Tooltip";

type Me = Pick<Member, "name" | "avatar">;

export function PartyStart({ onStart, me, link }: { onStart?: () => void; me: Me; link?: ReactNode }) {
  return (
    <div className="party-pane party-start-pane">
      <div className="party-start-head">
        <span className="party-start-mark" aria-hidden><WatchParty size={24} /></span>
        <h3 className="party-start-title">Watch Party</h3>
        <p className="party-lede">
          {onStart
            ? "Everyone plays from their own sources. Pausing, seeking and changing episodes happen for the whole room."
            : "This file is on your device, so a party can't follow it: everyone would need the same file on theirs."}
        </p>
      </div>
      {onStart && <Button variant="primary" className="party-start" onClick={onStart}>Start a Watch Party</Button>}
      <div className="party-or" aria-hidden><span>or join with a code</span></div>
      <JoinForm me={me} slots />
      {link && (
        <>
          <div className="party-or" aria-hidden><span>or watch a link</span></div>
          {link}
        </>
      )}
    </div>
  );
}

export function useWatchLink(me: Me, onDone?: () => void) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const alive = useRef(true);
  useEffect(() => ((alive.current = true), () => void (alive.current = false)), []);
  const submit = () => {
    if (busy) return;
    const link = checkLink(text);
    if (!link.ok) return setError(link.reason);
    setBusy(true);
    setError(null);
    void watchLink(link.url, me, { wanted: () => alive.current }).then((wrong) => {
      if (!alive.current) return;
      setBusy(false);
      if (wrong) return setError(wrong);
      setText("");
      onDone?.();
    });
  };
  return { text, change: (v: string) => (setText(v), setError(null)), submit, busy, error };
}

export function LinkForm({ me, onDone }: { me: Me; onDone?: () => void }) {
  return <PartyLinkField me={me} onDone={onDone} variant="menu" />;
}

export function PartyInvite({ party, leave = true, autoFocus }: { party: PartyState; leave?: boolean; autoFocus?: boolean }) {
  const { invite, copied, copy } = useInviteCopy(party);
  return (
    <div className="party-pane party-swap">
      <span className="party-kicker">Party code</span>
      <PartyCode party={party} />
      {(roomTrouble(party) ?? leave) && <p className="party-lede">{roomTrouble(party) ?? "Friends join from their profile menu with this code."}</p>}
      <div className="party-buttons">
        {nativeDialogsAvailable ? (
          <Button variant={leave ? "primary" : "glass"} autoFocus={autoFocus} onClick={(e) => shareInvite(invite, e.currentTarget)}>Share Invite</Button>
        ) : (
          <Button variant={leave ? "primary" : "glass"} className="party-copy" onClick={copy} data-copied={copied} autoFocus={autoFocus}>
            <span className="party-copy-label" data-shown={!copied}>Copy Invite</span>
            <span className="party-copy-label" data-shown={copied} aria-hidden={!copied}><Check size={16} /> Copied</span>
          </Button>
        )}
        {leave && <Button variant="glass" onClick={leaveParty}>Leave Party</Button>}
      </div>
    </div>
  );
}

export function PartyCodeChip({ party }: { party: PartyState }) {
  const { invite, copied, copy } = useInviteCopy(party);
  const trouble = roomTrouble(party);
  return (
    <div className="party-pane">
      <span className="party-kicker">Party code</span>
      <div className="party-code-chip">
        <PartyCode party={party} />
        {nativeDialogsAvailable ? (
          <Tip content="Share invite" side="top">
            <button type="button" className="party-code-copy" aria-label="Share invite" onClick={(e) => shareInvite(invite, e.currentTarget)}><Share size={16} /></button>
          </Tip>
        ) : (
          <Tip content={copied ? "Copied" : "Copy invite"} closeOnPress={false} side="top">
            <button type="button" className="party-code-copy" aria-label={copied ? "Copied" : "Copy invite"} onClick={copy}>
              <SwapIcon state={copied ? "copied" : "copy"}>{copied ? <Check size={16} /> : <Copy size={16} />}</SwapIcon>
            </button>
          </Tip>
        )}
      </div>
      {trouble && <p className="party-lede">{trouble}</p>}
    </div>
  );
}

const PartyCode = ({ party }: { party: PartyState }) => (
  <div className="party-code tabular" aria-label={`Party code ${party.code.split("").join(" ")}`}>
    {party.code.split("").map((c, i) => <span key={i}>{c}</span>)}
  </div>
);

export const roomTrouble = (party: PartyState) =>
  party.error ?? (party.status === "error" ? "Connection lost. Reconnecting…" : party.status === "connecting" ? "Opening the room…" : null);

export function useInviteCopy(party: PartyState) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const label = party.playback?.media.label?.trim();
  const deepLink = `polarity://party/${party.code}`;
  const invite = label ? `Watch ${label} with me on Polarity · ${deepLink} (Party code: ${party.code})` : `Watch with me on Polarity · ${deepLink} (Party code: ${party.code})`;
  const copy = () =>
    void navigator.clipboard.writeText(invite).then(() => {
      setCopied(true);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setCopied(false), 1800);
    });
  return { invite, copied, copy };
}

function memberDetail(party: PartyState, m: Member) {
  const status = memberStatus(m, party.playback);
  const late = m.id !== party.me && (status === "Watching" || status === "Buffering") ? behind(m.id) : undefined;
  const text = late ? `${status} · ${Math.round(late)} s behind` : status;
  return m.id === party.hostId ? `Host · ${text}` : text;
}

export function PartyMembers({ party }: { party: PartyState }) {
  const host = party.hostId === party.me;
  return (
    <>
      {host && party.knockers.length > 0 && (
        <ul className="party-members party-knockers" aria-label="Waiting to join">
          {party.knockers.map((m) => (
            <li key={m.id} className="party-member">
              <Avatar id={m.avatar} />
              <span className="party-member-text">
                <span className="party-member-name">{m.name}</span>
                <span className="party-member-detail">Wants to join</span>
              </span>
              <span className="party-member-actions">
                <Button variant="primary" className="party-mini" onClick={() => admit(m.id)}>Let In</Button>
                <Button variant="glass" className="party-mini" onClick={() => deny(m.id)} aria-label={`Don't let ${m.name} in`}>Decline</Button>
              </span>
            </li>
          ))}
        </ul>
      )}
      <ul className="party-members party-swap">
        <AnimatePresence initial={false} mode="popLayout">
          {party.members.map((m) => (
            <motion.li
              key={m.id}
              layout="position"
              className="party-member"
              initial={{ opacity: 0, y: 6 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, transition: { duration: 0.15, ease: ease.out } }}
              transition={{ duration: 0.22, ease: ease.out }}
            >
              <Avatar id={m.avatar} />
              <span className="party-member-text">
                <span className="party-member-name">
                  {m.name}
                  {m.id === party.me && <span className="muted"> (You)</span>}
                </span>
                <span className="party-member-detail" data-lost={m.lost || undefined}>{memberDetail(party, m)}</span>
              </span>
              {(m.waiting || m.buffering) && !m.away && !m.lost && <Spinner size={16} label={memberStatus(m, party.playback)} />}
              {host && m.id !== party.me && (
                <MenuRoot>
                  <MenuTrigger className={iconButtonClass("plain", "party-member-more")} aria-label={`${m.name}: host actions`}><More size={20} /></MenuTrigger>
                  <MenuPopup align="end" aria-label={m.name}>
                    {!m.lost && <MenuItem icon={<Star size={16} />} onClick={() => makeHost(m.id)}>Make Host</MenuItem>}
                    <MenuItem icon={<Minus size={16} />} onClick={() => kick(m.id)}>Remove from Party</MenuItem>
                  </MenuPopup>
                </MenuRoot>
              )}
            </motion.li>
          ))}
        </AnimatePresence>
      </ul>
    </>
  );
}

export function useJoinParty(me: Me, onJoined?: () => void) {
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = (value = code) => {
    if (busy) return;
    if (value.length < CODE_LENGTH) return setError("Party codes are 6 letters and numbers.");
    setBusy(true);
    setError(null);
    joinParty(value, me).then(
      () => (setBusy(false), onJoined?.()),
      (e: Error) => (setBusy(false), setError(e.message)),
    );
  };
  const change = (text: string) => {
    const v = normalizeCode(text);
    setCode(v);
    setError(null);
    if (v.length === CODE_LENGTH && v !== code) submit(v);
  };
  return { code, change, submit, busy, error };
}

export function KnockNote() {
  const party = useParty();
  const waiting = !!party?.knocking && party.rules.approve;
  return <p className="party-join-note" role="status" data-shown={waiting}>{waiting ? "Waiting for the host to let you in…" : null}</p>;
}

export function JoinForm({ me, onJoined, slots = false }: { me: Me; onJoined?: () => void; slots?: boolean }) {
  return <PartyCodeField me={me} onJoined={onJoined} variant="menu" slots={slots} />;
}

export function PartyFaces({ party }: { party: PartyState }) {
  const shown = party.members.slice(0, 3);
  const extra = party.members.length - shown.length;
  return (
    <>
      <AnimatePresence initial={false} mode="popLayout">
        {shown.map((m) => (
          <motion.span
            key={m.id}
            layout="position"
            className="party-face"
            initial={{ opacity: 0, scale: 0.8 }}
            animate={{ opacity: 1, scale: 1 }}
            exit={{ opacity: 0, scale: 0.8, transition: { duration: 0.14, ease: ease.out } }}
            transition={{ duration: 0.2, ease: ease.out }}
          >
            <Avatar id={m.avatar} />
          </motion.span>
        ))}
      </AnimatePresence>
      {extra > 0 && <span className="party-extra tabular">+{extra}</span>}
      {party.hostId === party.me && party.knockers.length > 0 && <span className="party-knock-dot" aria-hidden />}
    </>
  );
}

export function partyBadgeLabel(party: PartyState) {
  const waiting = party.hostId === party.me ? party.knockers.length : 0;
  return `Watch party, ${party.members.length} watching${waiting ? `, ${waiting} waiting to join` : ""}`;
}

export function PartyBadge({ party, onOpen }: { party: PartyState; onOpen: () => void }) {
  return (
    <Tip content="Watch party" side="bottom">
      <button className="party-badge pressable" onClick={onOpen} aria-label={partyBadgeLabel(party)} data-status={party.status}>
        <PartyFaces party={party} />
      </button>
    </Tip>
  );
}

export function PartyHold({ party, videoId }: { party: PartyState; videoId: string }) {
  const text = partyHoldText(party, videoId);
  const { shown } = usePresence(text, 140);
  return (
    <div className="party-hold t-callout" data-shown={!!text} role="status" aria-live="polite">
      {shown && <Spinner size={16} />}
      <span>{shown}</span>
    </div>
  );
}

export function partyHoldText(party: PartyState, videoId: string): string | null {
  const pb = party.playback;
  const stalled = (m: Member) => party.rules.stall && (m.buffering || party.positions[m.id]?.stalled);
  const waiters = party.members.filter((m) => (m.waiting || stalled(m)) && !m.away && m.id !== party.me);
  if (party.error) return "Watch party unavailable";
  if (party.status === "error") return "Reconnecting to the party…";
  return pb?.held && pb.media.videoId === videoId && waiters.length
    ? `Waiting for ${waiters.length === 1 ? waiters[0].name : `${waiters.length} people`}…`
    : null;
}

export function PartyNotes({ party }: { party: PartyState }) {
  return (
    <div className="party-notes" aria-live="polite">
      <AnimatePresence initial={false} mode="popLayout">
        {party.notes.map((n) => (
          <motion.div
            key={n.id}
            layout="position"
            className="party-note"
            data-system={n.system || undefined}
            initial={{ opacity: 0, y: 8, scale: 0.97 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, scale: 0.97, transition: { duration: 0.16, ease: ease.out } }}
            transition={{ duration: 0.24, ease: ease.out }}
          >
            {n.who && <Avatar id={n.who.avatar} />}
            <span>{n.system ? n.text : <><strong>{n.who?.name ?? "Someone"}</strong> {n.text}</>}</span>
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  );
}
