import { useEffect, useRef, useState, type ReactNode } from "react";
import { ArrowUp } from "lucide-react";
import {
  CODE_LENGTH,
  PARTY_REACTIONS,
  closePartySurface,
  endParty,
  openPartySurface,
  partyLog,
  partyRoute,
  sendChat,
  sendReaction,
  setRules,
  type Member,
  type PartyMedia,
  type PartyState,
  type PartySurface,
  type RoomRules,
} from "../../lib/party";
import { osName } from "../../lib/platform";
import { useRouter } from "../../lib/router";
import { useLayer } from "../../lib/ui";
import { appVersion } from "../../lib/updater";
import { BusyLabel } from "../BusyLabel";
import { Button } from "../ui/Button";
import { Switch } from "../ui/Switch";
import { KnockNote, useJoinParty, useWatchLink } from "../party/PartyUI";

export type PartyMe = Pick<Member, "name" | "avatar">;

export function usePartySurface(name: PartySurface, open: boolean) {
  useEffect(() => {
    if (!open) return;
    openPartySurface(name);
    return () => closePartySurface(name);
  }, [name, open]);
}

export function PartyConfirmModal({ titleId, title, onEscape, children }: { titleId: string; title: string; onEscape: () => void; children: ReactNode }) {
  const root = useRef<HTMLDivElement>(null);
  useLayer(root, true, onEscape);
  return (
    <div className="party-link-confirm" role="dialog" aria-modal="true" aria-labelledby={titleId} ref={root} tabIndex={-1} data-layer data-nav-scope>
      <div className="party-link-card">
        <h2 id={titleId} className="t-title2">{title}</h2>
        {children}
      </div>
    </div>
  );
}

export function LinkConfirm({ url, from, onPlay, onLater }: { url: string; from?: string; onPlay: () => void; onLater: () => void }) {
  return (
    <PartyConfirmModal titleId="party-link-title" title={from ? `${from} put on a link` : "The party put on a link"} onEscape={onLater}>
      <p className="t-callout">Your app opens it itself, from this address:</p>
      <p className="party-link-url" data-testid="party-link-url">
        {url}
      </p>
      <p className="t-callout">Play it only if you trust where it goes.</p>
      <div className="player-status-actions">
        <Button variant="glass" onClick={onLater}>
          Not Now
        </Button>
        <Button variant="primary" onClick={onPlay} autoFocus>
          Play
        </Button>
      </div>
    </PartyConfirmModal>
  );
}

export type PartyLinkConfirmRequest = { media: PartyMedia; from?: Member };
type LinkConfirmer = (req: PartyLinkConfirmRequest) => void;
let linkConfirmer: LinkConfirmer | null = null;
export function setPartyLinkConfirmer(fn: LinkConfirmer) {
  linkConfirmer = fn;
  return () => { if (linkConfirmer === fn) linkConfirmer = null; };
}

export function useCopyPartyLog() {
  const [copied, setCopied] = useState<"yes" | "no" | null>(null);
  useEffect(() => {
    if (!copied) return;
    const t = window.setTimeout(() => setCopied(null), 2500);
    return () => window.clearTimeout(t);
  }, [copied]);
  const copy = async () => {
    const app = await appVersion().catch(() => "unknown");
    navigator.clipboard.writeText(partyLog([`App ${app} on ${osName}`])).then(() => setCopied("yes"), () => setCopied("no"));
  };
  return { copied, copy };
}

export function useConfirmEndParty() {
  const [confirm, setConfirm] = useState(false);
  useEffect(() => {
    if (!confirm) return;
    const t = window.setTimeout(() => setConfirm(false), 4000);
    return () => window.clearTimeout(t);
  }, [confirm]);
  return { confirm, press: () => (confirm ? endParty() : setConfirm(true)) };
}

export function usePartyStreamNav(party: PartyState, onGo?: () => void) {
  const { current, navigate, replace } = useRouter();
  const media = party.playback?.media;
  const onRoomVideo = !!media && current.name === "player" && current.videoId === media.videoId;
  const [asking, setAsking] = useState<PartyLinkConfirmRequest | null>(null);
  usePartySurface("link", !!asking);
  useEffect(() => {
    setAsking((prev) => (prev && (!media || party.knocking || prev.media.videoId !== media.videoId) ? null : prev));
  }, [media, party.knocking]);
  const goDirect = (target: PartyMedia) => {
    (current.name === "player" ? replace : navigate)(partyRoute(target));
    onGo?.();
  };
  const go = () => {
    if (!media) return;
    if (media.url && party.playback?.by !== party.me) {
      const req: PartyLinkConfirmRequest = { media, from: party.members.find((x) => x.id === party.playback?.by) };
      if (linkConfirmer) {
        onGo?.();
        linkConfirmer(req);
      } else {
        setAsking(req);
      }
      return;
    }
    goDirect(media);
  };
  const confirm = asking ? (
    <LinkConfirm
      url={asking.media.url!}
      from={asking.from?.name}
      onPlay={() => {
        const target = asking.media;
        setAsking(null);
        goDirect(target);
      }}
      onLater={() => setAsking(null)}
    />
  ) : null;
  return { media, onRoomVideo, go, confirm };
}

export function PartyChatPanel({ party, variant }: { party: PartyState; variant: "desk" | "menu" }) {
  const [draft, setDraft] = useState("");
  const listRef = useRef<HTMLUListElement>(null);
  const chat = party.chat ?? [];
  const lastChatId = chat[chat.length - 1]?.id;
  useEffect(() => {
    if (listRef.current) listRef.current.scrollTop = listRef.current.scrollHeight;
  }, [lastChatId]);

  if (party.knocking) return null;
  const desk = variant === "desk";
  const reactions = (
    <div className={desk ? "dk-pp-reacts" : "party-react-bar"} role="group" aria-label="Send reaction">
      {PARTY_REACTIONS.map((emoji) => (
        <button key={emoji} type="button" className={desk ? undefined : "party-react-btn pressable"} aria-label={`React with ${emoji}`} onClick={() => sendReaction(emoji)}>
          {emoji}
        </button>
      ))}
    </div>
  );
  const log = chat.length > 0 && (
    <ul className={desk ? "dk-pp-chat-log" : "party-chat-log"} ref={listRef} aria-label="Party chat">
      {chat.slice(-20).map((m) => (
        <li key={m.id} className={desk ? undefined : "party-chat-line"}>
          <strong className={desk ? undefined : "party-chat-who"}>{m.who?.name ?? "Guest"}</strong>
          {desk ? <> {m.text}</> : <span className="party-chat-text">{m.text}</span>}
        </li>
      ))}
    </ul>
  );
  const form = (
    <form className={desk ? "dk-pp-field" : "party-chat-form"} onSubmit={(e) => (e.preventDefault(), sendChat(draft) && setDraft(""))}>
      <input type={desk ? undefined : "text"} className={desk ? undefined : "party-chat-input"} aria-label="Send a message to the party" placeholder="Say something…" maxLength={240} value={draft} onChange={(e) => setDraft(e.target.value)} />
      {desk ? (
        <button type="submit" className="dk-pp-send" aria-label="Send" disabled={!draft.trim()}><ArrowUp aria-hidden /></button>
      ) : (
        <Button variant="glass" size="sm" type="submit" disabled={!draft.trim()}>Send</Button>
      )}
    </form>
  );

  return <div className={desk ? "dk-pp-chat" : "party-social"}>{desk ? <>{log}{form}{reactions}</> : <>{reactions}{log}{form}</>}</div>;
}

export function PartyCodeField({ me, onJoined, variant, slots = false }: { me: PartyMe; onJoined?: () => void; variant: "desk" | "menu"; slots?: boolean }) {
  const { code, change, submit, busy, error } = useJoinParty(me, onJoined);
  const desk = variant === "desk";
  const useSlots = desk || slots;
  const input = (
    <input
      className={desk ? "dk-pp-cells-input tabular" : slots ? "party-join-input party-slots-input tabular" : "party-join-input tabular"}
      aria-label="Party code"
      placeholder={useSlots ? undefined : "Party code"}
      autoComplete="off"
      spellCheck={false}
      value={code}
      aria-invalid={desk ? !!error : undefined}
      data-invalid={desk ? undefined : !!error}
      onChange={(e) => change(e.target.value)}
    />
  );
  const field = useSlots ? (
    <label className={desk ? "dk-pp-cells" : "party-slots"} data-invalid={!!error || undefined}>
      {input}
      <span className={desk ? "dk-pp-cells-row tabular" : "party-slots-row tabular"} aria-hidden>
        {Array.from({ length: CODE_LENGTH }, (_, i) => (
          <span key={i} data-filled={!!code[i] || undefined} data-next={i === Math.min(code.length, CODE_LENGTH - 1) || undefined}>{code[i] ?? ""}</span>
        ))}
      </span>
    </label>
  ) : input;
  const btn = desk ? (
    <button type="submit" className="dk-pp-pill" disabled={busy || !code} aria-busy={busy}><BusyLabel busy={busy}>Join</BusyLabel></button>
  ) : (
    <Button variant="glass" className="party-join-btn" type="submit" disabled={busy || !code} aria-busy={busy}><BusyLabel busy={busy}>Join</BusyLabel></Button>
  );

  return (
    <form className={desk ? "dk-pp-join" : "party-join"} data-slots={!desk && slots ? true : undefined} onSubmit={(e) => (e.preventDefault(), submit())}>
      {desk ? <div className="dk-pp-join-row">{field}{btn}</div> : <>{field}{btn}</>}
      <p className={desk ? "dk-pp-error" : "party-join-error"} role="alert" data-shown={!!error}>{error}</p>
      <KnockNote />
    </form>
  );
}

export function PartyLinkField({ me, onDone, variant }: { me: PartyMe; onDone?: () => void; variant: "desk" | "menu" }) {
  const { text, change, submit, busy, error } = useWatchLink(me, onDone);
  const desk = variant === "desk";
  const input = (
    <input
      className={desk ? undefined : "party-join-input"}
      aria-label="Video link"
      placeholder={desk ? "YouTube, a video file or a stream" : "https://… (YouTube, video file or stream)"}
      type="url"
      inputMode="url"
      autoComplete="off"
      spellCheck={false}
      value={text}
      aria-invalid={desk ? !!error : undefined}
      data-invalid={desk ? undefined : !!error}
      onChange={(e) => change(e.target.value)}
    />
  );
  const btn = desk ? (
    <button type="submit" className="dk-pp-field-btn" disabled={busy || !text.trim()} aria-busy={busy}><BusyLabel busy={busy}>Watch</BusyLabel></button>
  ) : (
    <Button variant="glass" className="party-join-btn" type="submit" disabled={busy || !text.trim()} aria-busy={busy}><BusyLabel busy={busy}>Watch</BusyLabel></Button>
  );

  return (
    <form className={desk ? "dk-pp-join" : "party-join party-link"} noValidate onSubmit={(e) => (e.preventDefault(), submit())}>
      {desk ? <div className="dk-pp-field" data-invalid={!!error || undefined}>{input}{btn}</div> : <>{input}{btn}</>}
      <p className={desk ? "dk-pp-error" : "party-join-error"} role="alert" data-shown={!!error}>{error}</p>
    </form>
  );
}

export function PartySwitchRow({ label, caption, checked, onChange, desk = false, icon }: { label: string; caption: string; checked: boolean; onChange: (on: boolean) => void; desk?: boolean; icon?: ReactNode }) {
  return (
    <label className={desk ? "dk-pp-switch" : "party-switch"}>
      <span className={desk ? "dk-pp-row-text" : "party-switch-text"}>
        <span className={desk ? "dk-pp-row-label" : undefined}>{icon}{icon ? " " : null}{label}</span>
        <span className={desk ? "dk-pp-row-detail" : "party-switch-caption"}>{caption}</span>
      </span>
      <Switch checked={checked} onChange={onChange} />
    </label>
  );
}

export function ruleRows(rules: RoomRules): { label: string; caption: string; checked: boolean; set: (on: boolean) => void }[] {
  return [
    { label: "Lock party", caption: "No new joins: the code stops working until you unlock it", checked: rules.locked, set: (locked) => setRules({ locked }) },
    { label: "Approve joins", caption: "New people wait until you let them in", checked: rules.approve, set: (approve) => setRules({ approve }) },
    { label: "Only I control playback", caption: "Play, pause, seeking and changing episodes", checked: rules.control === "host", set: (on) => setRules({ control: on ? "host" : "everyone" }) },
    { label: "Wait for everyone", caption: "Hold playback while someone is loading", checked: rules.wait, set: (wait) => setRules({ wait }) },
    { label: "Pause when someone is buffering", caption: "Hold playback while someone's video stalls", checked: rules.stall, set: (stall) => setRules({ stall }) },
  ];
}
