import "./deskParty.css";
import { memo, useEffect, useRef, useState, type ReactNode } from "react";
import { ArrowUp, Check, Copy, FileText, LogOut, Play, Power, RefreshCw, Share, Users } from "lucide-react";
import {
  CODE_LENGTH,
  endParty,
  leaveParty,
  PARTY_REACTIONS,
  partyLog,
  partyRoute,
  sendChat,
  sendReaction,
  setQuiet,
  syncEveryone,
  syncNow,
  type Member,
  type PartyState,
} from "../lib/party";
import { anchorOf, nativeDialogsAvailable, osName, shareNatively } from "../lib/platform";
import { warnFailed } from "../lib/errors";
import { useRouter } from "../lib/router";
import { appVersion } from "../lib/updater";
import { BusyLabel } from "../components/BusyLabel";
import { Switch } from "../components/ui/Switch";
import { KnockNote, PartyMembers, roomTrouble, useInviteCopy, useJoinParty, useWatchLink } from "../components/party/PartyUI";
import { PartyInviteFriends, ruleRows } from "../components/party/PartyMenu";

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

/* ───────────── not in a party ───────────── */

function Start({ me, onStart, link, onClose }: { me: Me; onStart?: () => void; link: boolean; onClose: () => void }) {
  return (
    <div className="dk-pp">
      <section className="dk-pp-sec dk-pp-intro">
        <p className="dk-pp-lede">
          {onStart
            ? "Everyone plays from their own sources. Pausing, seeking and changing episodes happen for the whole room."
            : "This file is on your device, so a party can't follow it: everyone would need the same file on theirs."}
        </p>
        {onStart && (
          <button type="button" className="dk-pp-primary" onClick={onStart}>
            Start a Watch Party
          </button>
        )}
      </section>
      <section className="dk-pp-sec">
        <h3 className="dk-pp-heading">Join with a code</h3>
        <CodeField me={me} />
      </section>
      {link && (
        <section className="dk-pp-sec">
          <h3 className="dk-pp-heading">Watch a link</h3>
          <LinkField me={me} onDone={onClose} />
        </section>
      )}
    </div>
  );
}

/** Six cells over one real field: typing, pasting and the keyboard stay the input's; it joins once complete. */
function CodeField({ me }: { me: Me }) {
  const { code, change, submit, busy, error } = useJoinParty(me);
  return (
    <form
      className="dk-pp-join"
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      <div className="dk-pp-join-row">
        <label className="dk-pp-cells" data-invalid={!!error || undefined}>
          <input
            className="dk-pp-cells-input tabular"
            aria-label="Party code"
            autoComplete="off"
            spellCheck={false}
            maxLength={CODE_LENGTH + 8} // room for pasted spaces and dashes
            value={code}
            aria-invalid={!!error}
            onChange={(e) => change(e.target.value)}
          />
          <span className="dk-pp-cells-row tabular" aria-hidden>
            {Array.from({ length: CODE_LENGTH }, (_, i) => (
              <span key={i} data-filled={!!code[i] || undefined} data-next={i === Math.min(code.length, CODE_LENGTH - 1) || undefined}>
                {code[i] ?? ""}
              </span>
            ))}
          </span>
        </label>
        <button type="submit" className="dk-pp-pill" disabled={busy || !code} aria-busy={busy}>
          <BusyLabel busy={busy}>Join</BusyLabel>
        </button>
      </div>
      <p className="dk-pp-error" role="alert" data-shown={!!error}>
        {error}
      </p>
      <KnockNote />
    </form>
  );
}

/** One field, the button inside its end. */
function LinkField({ me, onDone }: { me: Me; onDone?: () => void }) {
  const { text, change, submit, busy, error } = useWatchLink(me, onDone);
  return (
    <form
      className="dk-pp-join"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      <div className="dk-pp-field" data-invalid={!!error || undefined}>
        <input
          aria-label="Video link"
          placeholder="YouTube, a video file or a stream"
          type="url"
          inputMode="url"
          autoComplete="off"
          spellCheck={false}
          value={text}
          aria-invalid={!!error}
          onChange={(e) => change(e.target.value)}
        />
        <button type="submit" className="dk-pp-field-btn" disabled={busy || !text.trim()} aria-busy={busy}>
          <BusyLabel busy={busy}>Watch</BusyLabel>
        </button>
      </div>
      <p className="dk-pp-error" role="alert" data-shown={!!error}>
        {error}
      </p>
    </form>
  );
}

/* ───────────── in a party ───────────── */

function Room({ party, me, link, onClose }: { party: PartyState; me: Me; link: boolean; onClose: () => void }) {
  const host = party.hostId === party.me;
  return (
    <div className="dk-pp">
      <Invite party={party} />
      <section className="dk-pp-sec" aria-label="Members">
        <h3 className="dk-pp-heading">
          Watching <span className="dk-pp-count tabular">{party.members.length}</span>
        </h3>
        <div className="dk-pp-members">
          <PartyMembers party={party} />
        </div>
      </section>
      {!party.knocking && (
        <section className="dk-pp-sec" aria-label="Reactions and chat">
          <h3 className="dk-pp-heading">Chat</h3>
          <Chat party={party} />
        </section>
      )}
      <section className="dk-pp-sec dk-pp-rows" aria-label="Playback">
        <StreamRow party={party} onGo={onClose} />
        {host && party.playback && (
          <Row icon={<Users />} label="Sync everyone" detail="Bring everyone to where you are" onClick={() => syncEveryone()} />
        )}
        <Row icon={<LogOut />} label="Leave party" onClick={leaveParty} />
      </section>
      <section className="dk-pp-sec" aria-label="Room settings">
        <h3 className="dk-pp-heading">{host ? "Room settings" : "Sound"}</h3>
        <SwitchRow label="Mute party sounds" caption="No chimes or join and leave notices" checked={party.quiet} onChange={setQuiet} />
        {host && ruleRows(party.rules).map((r) => <SwitchRow key={r.label} label={r.label} caption={r.caption} checked={r.checked} onChange={r.set} />)}
      </section>
      {link && (
        <section className="dk-pp-sec">
          <h3 className="dk-pp-heading">Watch a link</h3>
          <LinkField me={me} onDone={onClose} />
        </section>
      )}
      <section className="dk-pp-sec dk-pp-rows dk-pp-quiet">
        <CopyLogRow />
        {host && <EndRow />}
      </section>
    </div>
  );
}

/** The code, large, and sharing it; what's wrong with the room, if anything, under it. */
function Invite({ party }: { party: PartyState }) {
  const { invite, copied, copy } = useInviteCopy(party);
  const trouble = roomTrouble(party);
  return (
    <section className="dk-pp-sec dk-pp-invite" aria-label="Invite">
      <span className="dk-pp-label">Party code</span>
      <div className="dk-pp-code-row">
        <span className="dk-pp-code tabular" aria-label={`Party code ${party.code.split("").join(" ")}`}>
          {party.code}
        </span>
        {nativeDialogsAvailable ? (
          <button
            type="button"
            className="dk-pp-pill"
            autoFocus
            onClick={(e) => void shareNatively({ text: invite, anchor: anchorOf(e.currentTarget) }).catch(warnFailed("share sheet"))}
          >
            <Share aria-hidden /> Share invite
          </button>
        ) : (
          // Focus comes here when the party starts: what it replaces is gone (#247).
          <button type="button" className="dk-pp-pill" data-copied={copied || undefined} autoFocus onClick={copy}>
            <span className="dk-pp-swap" data-shown={!copied}>
              <Copy aria-hidden /> Copy invite
            </span>
            <span className="dk-pp-swap" data-shown={copied} aria-hidden={!copied}>
              <Check aria-hidden /> Copied
            </span>
          </button>
        )}
      </div>
      <p className="dk-pp-note" data-trouble={!!trouble || undefined}>
        {trouble ?? "Friends join from their profile menu with this code."}
      </p>
      <div className="dk-pp-friends">
        <PartyInviteFriends party={party} />
      </div>
    </section>
  );
}

/** Reactions, the last lines said, and a field with its send button inside. */
function Chat({ party }: { party: PartyState }) {
  const [draft, setDraft] = useState("");
  const log = useRef<HTMLUListElement>(null);
  const chat = party.chat ?? [];
  useEffect(() => {
    const el = log.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [chat.length]);
  return (
    <div className="dk-pp-chat">
      {chat.length > 0 && (
        <ul className="dk-pp-chat-log" ref={log} aria-label="Party chat">
          {chat.slice(-20).map((m) => (
            <li key={m.id}>
              <strong>{m.who?.name ?? "Guest"}</strong> {m.text}
            </li>
          ))}
        </ul>
      )}
      <form
        className="dk-pp-field"
        onSubmit={(e) => {
          e.preventDefault();
          if (sendChat(draft)) setDraft("");
        }}
      >
        <input aria-label="Send a message to the party" placeholder="Say something…" maxLength={240} value={draft} onChange={(e) => setDraft(e.target.value)} />
        <button type="submit" className="dk-pp-send" aria-label="Send" disabled={!draft.trim()}>
          <ArrowUp aria-hidden />
        </button>
      </form>
      <div className="dk-pp-reacts" role="group" aria-label="Send reaction">
        {PARTY_REACTIONS.map((emoji) => (
          <button key={emoji} type="button" aria-label={`React with ${emoji}`} onClick={() => sendReaction(emoji)}>
            {emoji}
          </button>
        ))}
      </div>
    </div>
  );
}

/** On the room's video: back in step with it. Elsewhere: go to what the room is watching. */
function StreamRow({ party, onGo }: { party: PartyState; onGo: () => void }) {
  const { current, navigate, replace } = useRouter();
  const media = party.playback?.media;
  if (!media) return null;
  if (current.name === "player" && current.videoId === media.videoId) {
    return <Row icon={<RefreshCw />} label="Sync now" detail="Catch up with the room" onClick={syncNow} />;
  }
  const go = () => {
    const route = partyRoute(media);
    if (current.name === "player") replace(route);
    else navigate(route);
    onGo();
  };
  return <Row icon={<Play />} label="Go to the current stream" detail={media.label} onClick={go} />;
}

function Row({ icon, label, detail, onClick, tone }: { icon: ReactNode; label: ReactNode; detail?: ReactNode; onClick: () => void; tone?: "danger" }) {
  return (
    <button type="button" className="dk-pp-row" data-tone={tone} onClick={onClick}>
      <span className="dk-pp-row-icon" aria-hidden>
        {icon}
      </span>
      <span className="dk-pp-row-text">
        <span className="dk-pp-row-label">{label}</span>
        {detail && <span className="dk-pp-row-detail">{detail}</span>}
      </span>
    </button>
  );
}

function SwitchRow({ label, caption, checked, onChange }: { label: string; caption: string; checked: boolean; onChange: (on: boolean) => void }) {
  return (
    <label className="dk-pp-switch">
      <span className="dk-pp-row-text">
        <span className="dk-pp-row-label">{label}</span>
        <span className="dk-pp-row-detail">{caption}</span>
      </span>
      <Switch checked={checked} onChange={onChange} />
    </label>
  );
}

/** This device's party log (#203), to compare a session that went wrong from both ends. */
function CopyLogRow() {
  const [copied, setCopied] = useState<"yes" | "no" | null>(null);
  useEffect(() => {
    if (!copied) return;
    const t = window.setTimeout(() => setCopied(null), 2500);
    return () => window.clearTimeout(t);
  }, [copied]);
  const copy = async () => {
    const app = await appVersion().catch(() => "unknown");
    navigator.clipboard.writeText(partyLog([`App ${app} on ${osName}`])).then(
      () => setCopied("yes"),
      () => setCopied("no"),
    );
  };
  return <Row icon={<FileText />} label={copied === "yes" ? "Copied" : copied === "no" ? "Couldn't copy" : "Copy party log"} onClick={() => void copy()} />;
}

/** Ending the party for everyone, asked twice. */
function EndRow() {
  const [confirm, setConfirm] = useState(false);
  useEffect(() => {
    if (!confirm) return;
    const t = window.setTimeout(() => setConfirm(false), 4000);
    return () => window.clearTimeout(t);
  }, [confirm]);
  return (
    <span aria-live="polite">
      <Row icon={<Power />} tone="danger" label={confirm ? "End for everyone?" : "End party"} detail={confirm ? "Press again to end it" : undefined} onClick={() => (confirm ? endParty() : setConfirm(true))} />
    </span>
  );
}
