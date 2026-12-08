import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { t, useT, type TranslateFn } from "../../lib/i18n";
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
  type MemberStatus,
  type PartyState,
} from "../../lib/party";
import { ease, usePresence } from "../../lib/ui";
import { Avatar } from "../Avatar";
import { Check, Copy, Minus, More, Star, WatchParty } from "../icons";
import { PartyCodeField, PartyLinkField } from "../shared/party";
import { Spinner } from "../Spinner";
import { SwapIcon } from "../SwapIcon";
import { Button, iconButtonClass } from "../ui/Button";
import { MenuItem, MenuPopup, MenuRoot, MenuTrigger } from "../ui/Menu";
import { Tip } from "../ui/Tooltip";

type Me = Pick<Member, "name" | "avatar">;

export function PartyStart({ onStart, me, link }: { onStart?: () => void; me: Me; link?: ReactNode }) {
  const tr = useT();
  return (
    <div className="party-pane party-start-pane">
      <div className="party-start-head">
        <span className="party-start-mark" aria-hidden><WatchParty size={24} /></span>
        <h3 className="party-start-title">{tr("social.watchParty")}</h3>
        <p className="party-lede">
          {onStart ? tr("social.party.startLede") : tr("social.party.localFileLede")}
        </p>
      </div>
      {onStart && <Button variant="primary" className="party-start" onClick={onStart}>{tr("social.party.startButton")}</Button>}
      <div className="party-or" aria-hidden><span>{tr("social.party.orJoinWithCode")}</span></div>
      <JoinForm me={me} slots />
      {link && (
        <>
          <div className="party-or" aria-hidden><span>{tr("social.party.orWatchLink")}</span></div>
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
  const tr = useT();
  const { copied, copy } = useInviteCopy(party);
  return (
    <div className="party-pane party-swap">
      <span className="party-kicker">{tr("social.party.codeLabel")}</span>
      <PartyCode party={party} />
      {(roomTrouble(party) ?? leave) && <p className="party-lede">{roomTrouble(party) ?? tr("social.party.codeHint")}</p>}
      <div className="party-buttons">
        <Button variant={leave ? "primary" : "glass"} className="party-copy" onClick={copy} data-copied={copied} autoFocus={autoFocus}>
          <span className="party-copy-label" data-shown={!copied}>{tr("social.party.copyInvite")}</span>
          <span className="party-copy-label" data-shown={copied} aria-hidden={!copied}><Check size={16} /> {tr("common.copied")}</span>
        </Button>
        {leave && <Button variant="glass" onClick={leaveParty}>{tr("social.party.leaveParty")}</Button>}
      </div>
    </div>
  );
}

export function PartyCodeChip({ party }: { party: PartyState }) {
  const tr = useT();
  const { copied, copy } = useInviteCopy(party);
  const trouble = roomTrouble(party);
  return (
    <div className="party-pane">
      <span className="party-kicker">{tr("social.party.codeLabel")}</span>
      <div className="party-code-chip">
        <PartyCode party={party} />
        <Tip content={copied ? tr("common.copied") : tr("social.party.copyInviteLower")} closeOnPress={false} side="top">
          <button type="button" className="party-code-copy" aria-label={copied ? tr("common.copied") : tr("social.party.copyInviteLower")} onClick={copy}>
            <SwapIcon state={copied ? "copied" : "copy"}>{copied ? <Check size={16} /> : <Copy size={16} />}</SwapIcon>
          </button>
        </Tip>
      </div>
      {trouble && <p className="party-lede">{trouble}</p>}
    </div>
  );
}

function PartyCode({ party }: { party: PartyState }) {
  const tr = useT();
  return (
    <div className="party-code tabular" aria-label={tr("social.party.codeAria", { code: party.code.split("").join(" ") })}>
      {party.code.split("").map((c, i) => <span key={i}>{c}</span>)}
    </div>
  );
}

export const roomTrouble = (party: PartyState) =>
  party.error ?? (party.status === "error" ? t("social.party.connectionLost") : party.status === "connecting" ? t("social.party.openingRoom") : null);

export function useInviteCopy(party: PartyState) {
  const tr = useT();
  const [copied, setCopied] = useState(false);
  const timer = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const label = party.playback?.media.label?.trim();
  const deepLink = `polarity://party/${party.code}`;
  const invite = label
    ? tr("social.party.inviteMessageWithTitle", { code: party.code, link: deepLink, title: label })
    : tr("social.party.inviteMessage", { code: party.code, link: deepLink });
  const copy = () =>
    void navigator.clipboard.writeText(invite).then(() => {
      setCopied(true);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setCopied(false), 1800);
    });
  return { invite, copied, copy };
}

function memberStatusLabel(status: MemberStatus, tr: TranslateFn): string {
  switch (status) {
    case "Disconnected": return tr("social.party.statusDisconnected");
    case "Reconnecting": return tr("social.party.statusReconnecting");
    case "Away": return tr("social.party.statusAway");
    case "Loading": return tr("social.party.statusLoading");
    case "Buffering": return tr("social.party.statusBuffering");
    case "Paused": return tr("social.party.statusPaused");
    case "Watching": return tr("social.party.statusWatching");
  }
}

function memberDetail(party: PartyState, m: Member, tr: TranslateFn) {
  const status = memberStatus(m, party.playback);
  const statusText = memberStatusLabel(status, tr);
  const late = m.id !== party.me && (status === "Watching" || status === "Buffering") ? behind(m.id) : undefined;
  const text = late ? tr("social.party.statusBehind", { seconds: Math.round(late), status: statusText }) : statusText;
  return m.id === party.hostId ? tr("social.party.hostStatus", { status: text }) : text;
}

export function PartyMembers({ party }: { party: PartyState }) {
  const tr = useT();
  const host = party.hostId === party.me;
  return (
    <>
      {host && party.knockers.length > 0 && (
        <ul className="party-members party-knockers" aria-label={tr("social.party.waitingToJoinAria")}>
          {party.knockers.map((m) => (
            <li key={m.id} className="party-member">
              <Avatar id={m.avatar} />
              <span className="party-member-text">
                <span className="party-member-name">{m.name}</span>
                <span className="party-member-detail">{tr("social.party.wantsToJoin")}</span>
              </span>
              <span className="party-member-actions">
                <Button variant="primary" className="party-mini" onClick={() => admit(m.id)}>{tr("social.party.letIn")}</Button>
                <Button variant="glass" className="party-mini" onClick={() => deny(m.id)} aria-label={tr("social.party.denyAria", { name: m.name })}>{tr("social.friends.decline")}</Button>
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
                  {m.id === party.me && <span className="muted"> {tr("social.party.youTag")}</span>}
                </span>
                <span className="party-member-detail" data-lost={m.lost || undefined}>{memberDetail(party, m, tr)}</span>
              </span>
              {(m.waiting || m.buffering) && !m.away && !m.lost && <Spinner size={16} label={memberStatusLabel(memberStatus(m, party.playback), tr)} />}
              {host && m.id !== party.me && (
                <MenuRoot>
                  <MenuTrigger className={iconButtonClass("plain", "party-member-more")} aria-label={tr("social.party.hostActionsAria", { name: m.name })}><More size={20} /></MenuTrigger>
                  <MenuPopup align="end" aria-label={m.name}>
                    {!m.lost && <MenuItem icon={<Star size={16} />} onClick={() => makeHost(m.id)}>{tr("social.party.makeHost")}</MenuItem>}
                    <MenuItem icon={<Minus size={16} />} onClick={() => kick(m.id)}>{tr("social.party.removeFromParty")}</MenuItem>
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
    if (value.length < CODE_LENGTH) return setError(t("social.party.invalidCode"));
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
  const tr = useT();
  const party = useParty();
  const waiting = !!party?.knocking && party.rules.approve;
  return <p className="party-join-note" role="status" data-shown={waiting}>{waiting ? tr("social.party.waitingHost") : null}</p>;
}

export function JoinForm({ me, onJoined, slots = false }: { me: Me; onJoined?: () => void; slots?: boolean }) {
  return <PartyCodeField me={me} onJoined={onJoined} variant="menu" slots={slots} />;
}

export function JoinPartyBody({ me, done, className = "profile-sheet-join" }: { me: Me; done: () => void; className?: string }) {
  const tr = useT();
  return (
    <div className={className}>
      <p className="party-dialog-text">{tr("social.party.enterCodePrompt")}</p>
      <JoinForm me={me} onJoined={done} />
      <div className="party-or" aria-hidden><span>{tr("social.party.orWatchLinkTogether")}</span></div>
      <LinkForm me={me} onDone={done} />
    </div>
  );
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
  return waiting
    ? t("social.party.badgeAriaWaiting", { count: party.members.length, waiting })
    : t("social.party.badgeAria", { count: party.members.length });
}

export function PartyBadge({ party, onOpen }: { party: PartyState; onOpen: () => void }) {
  const tr = useT();
  return (
    <Tip content={tr("social.party.watchPartyLower")} side="bottom">
      <button className="party-badge pressable" onClick={onOpen} aria-label={partyBadgeLabel(party)} data-status={party.status}>
        <PartyFaces party={party} />
      </button>
    </Tip>
  );
}

export function PartyHold({ party, videoId }: { party: PartyState; videoId: string }) {
  useT();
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
  if (party.error) return t("social.party.unavailable");
  if (party.status === "error") return t("social.party.reconnectingToParty");
  if (!pb?.held || pb.media.videoId !== videoId || !waiters.length) return null;
  return waiters.length === 1
    ? t("social.party.waitingForPerson", { name: waiters[0].name })
    : t("social.party.waitingForPeople", { count: waiters.length });
}

export function PartyNotes({ party }: { party: PartyState }) {
  const tr = useT();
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
            <span>{n.system ? n.text : <><strong>{n.who?.name ?? tr("social.party.someone")}</strong> {n.text}</>}</span>
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  );
}
