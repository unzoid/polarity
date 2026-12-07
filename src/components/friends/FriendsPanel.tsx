import { Dialog } from "@base-ui/react/dialog";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/react/menu";
import { useEffect, useRef, useState, type ElementType, type ReactNode } from "react";
import { useAccount, type FriendEntry, type FriendPresence } from "../../lib/account";
import { errorMessage } from "../../lib/errors";
import {
  formatFriendCode, friendRank, friends, friendStatus, FRIEND_CODE_LENGTH,
  joiningText, normalizeFriendCode, setFriendsOpen, useFriends, useFriendsOpen,
} from "../../lib/friends";
import { getParty, joinParty, leaveParty, useParty } from "../../lib/party";
import { useNavigation } from "../../lib/router";
import { openSettings } from "../../lib/settings";
import { useDismiss, useFormFactor } from "../../lib/ui";
import { Avatar } from "../Avatar";
import { Check, Close, Copy, More, Users } from "../icons";
import { useProfileMenuHosts } from "../profileSheetHost";
import { Spinner } from "../Spinner";
import { SwapIcon } from "../SwapIcon";
import { Button, iconButtonClass } from "../ui/Button";
import { Tip } from "../ui/Tooltip";

export function FriendsPanel() {
  const open = useFriendsOpen();
  const inSheet = useProfileMenuHosts();
  return (
    <Dialog.Root
      open={open && !inSheet}
      onOpenChange={(o) => { if (!o) { if (getParty()?.knocking) leaveParty(); setFriendsOpen(false); } }}
    >
      <Dialog.Portal>
        <Dialog.Backdrop className="party-dialog-scrim" />
        <Dialog.Popup className="party-dialog friends-dialog">
          <div className="party-dialog-icon" aria-hidden><Users size={22} /></div>
          <Dialog.Title className="party-dialog-title">Friends</Dialog.Title>
          <FriendsBody />
          <Dialog.Close className={iconButtonClass("party")} aria-label="Close"><Close size={18} /></Dialog.Close>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export function FriendsBody({ inDialog = true }: { inDialog?: boolean }) {
  const Description: ElementType = inDialog ? Dialog.Description : "p";
  const state = useFriends();
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);
  const [error, setError] = useState<string | null>(null);
  const joinNote = joiningText(useParty());

  if (!state.checked) return state.profileId ? <div className="friends-loading"><Spinner size={22} /></div> : null;

  if (!state.settings) {
    const turnOn = () => {
      if (busyRef.current || busy) return;
      busyRef.current = true;
      setBusy(true);
      setError(null);
      friends.setOn(true).then(
        () => { busyRef.current = false; setBusy(false); },
        (e) => { busyRef.current = false; setBusy(false); setError(errorMessage(e)); },
      );
    };
    return (
      <>
        <Description className="party-dialog-text">
          Add friends with a friend code, see when they're online and what they're watching, and join their watch parties in one press. Off until you turn it on, for this profile only.
        </Description>
        <p className="friends-fine">Friends will see that you're online, what you watch, and can join your watch party. You can change each in Settings → Account.</p>
        <Button variant="primary" className="party-dialog-ok" busy={busy} disabled={busy} onClick={turnOn}>Turn On Friends</Button>
        <p className="party-join-error" role="alert" data-shown={!!(error ?? state.error)}>{error ?? state.error}</p>
      </>
    );
  }

  const incoming = state.entries.filter((e) => e.state === "pending" && e.incoming);
  const sent = state.entries.filter((e) => e.state === "pending" && !e.incoming);
  const blocked = state.entries.filter((e) => e.state === "blocked");
  const accepted = state.entries
    .filter((e) => e.state === "accepted")
    .sort((a, b) => friendRank(state.presence[a.id]) - friendRank(state.presence[b.id]) || a.name.localeCompare(b.name));

  return (
    <div className="friends-body">
      <OwnCode code={state.settings.code} />
      <AddFriend />
      {state.invites.length > 0 && (
        <Section title="Invites">
          {state.invites.map((i) => <InviteRow key={i.id} name={i.name} avatar={i.avatar} party={i.party} onDismiss={() => friends.dismissInvite(i.id)} />)}
        </Section>
      )}
      {incoming.length > 0 && (
        <Section title="Requests">
          {incoming.map((e) => (
            <Row
              key={e.id}
              name={e.name}
              avatar={e.avatar}
              line="Wants to be friends"
              actions={(onError) => (
                <>
                  <Act label="Accept" variant="primary" run={() => friends.respond(e.id, true)} onError={onError} />
                  <Act label="Decline" run={() => friends.respond(e.id, false)} onError={onError} />
                  <MoreMenu entry={e} remove={false} onError={onError} />
                </>
              )}
            />
          ))}
        </Section>
      )}
      <Section title="Friends">
        {accepted.length === 0 && <p className="friends-empty">No friends yet. Share your code, or add a friend by theirs.</p>}
        {accepted.map((e) => <FriendRow key={e.id} entry={e} presence={state.presence[e.id]} />)}
      </Section>
      {sent.length > 0 && (
        <Section title="Sent">
          {sent.map((e) => <Row key={e.id} name={e.name} avatar={e.avatar} line="Request sent" actions={(onError) => <Act label="Withdraw" run={() => friends.remove(e.id)} onError={onError} />} />)}
        </Section>
      )}
      {blocked.length > 0 && (
        <Section title="Blocked">
          {blocked.map((e) => <Row key={e.id} name={e.name} avatar={e.avatar} line="Blocked" actions={(onError) => <Act label="Unblock" run={() => friends.unblock(e.id)} onError={onError} />} />)}
        </Section>
      )}
      <p className="party-join-note" role="status" data-shown={!!joinNote}>{joinNote}</p>
      {inDialog && (
        <button type="button" className="friends-settings-link" onClick={() => (setFriendsOpen(false), openSettings("account"))}>
          What friends see: Settings → Account
        </button>
      )}
    </div>
  );
}

const Section = ({ title, children }: { title: string; children: ReactNode }) => (
  <section className="friends-section" aria-label={title}>
    <h3 className="party-kicker">{title}</h3>
    <ul className="friends-list">{children}</ul>
  </section>
);

function OwnCode({ code }: { code: string }) {
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const timer = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const copy = () => {
    void navigator.clipboard.writeText(`Add me as a friend on Polarity. Friend code: ${formatFriendCode(code)}`).then(() => {
      setCopied(true);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setCopied(false), 1800);
    });
  };
  return (
    <>
      <div className="friends-code-row">
        <div>
          <span className="party-kicker">Your friend code</span>
          <div className="friends-code tabular" aria-label={`Friend code ${code.split("").join(" ")}`}>{formatFriendCode(code)}</div>
        </div>
        <div className="friends-code-actions">
          <Tip content={copied ? "Copied" : "Copy friend code"} closeOnPress={false} side="top">
            <button type="button" className={iconButtonClass("plain")} aria-label={copied ? "Copied" : "Copy friend code"} onClick={copy}>
              <SwapIcon state={copied ? "copied" : "copy"}>{copied ? <Check size={18} /> : <Copy size={18} />}</SwapIcon>
            </button>
          </Tip>
          <FriendsMenu label="Friend code options" tip="Friend code options">
            <MenuItem className="menu-item" onSelect={() => (setError(null), void friends.newCode().catch((e) => setError(errorMessage(e))))}>
              <span>New Code (the old one stops working)</span>
            </MenuItem>
          </FriendsMenu>
        </div>
      </div>
      {error && <p className="friends-code-error" role="alert">{error}</p>}
    </>
  );
}

const ADDED = { sent: "Request sent.", accepted: "You're friends now.", already: "Already friends, or asked already.", blocked: "You blocked that profile." };

function AddFriend() {
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<{ text: string; error: boolean } | null>(null);
  const submit = () => {
    if (busy) return;
    setBusy(true);
    setNote(null);
    friends.add(code).then(
      (r) => (setBusy(false), setCode(""), setNote({ text: ADDED[r], error: false })),
      (e) => (setBusy(false), setNote({ text: errorMessage(e), error: true })),
    );
  };
  return (
    <form className="party-join friends-add" onSubmit={(e) => (e.preventDefault(), submit())}>
      <input className="party-join-input tabular" aria-label="Friend code" placeholder="Friend's code" autoComplete="off" spellCheck={false} maxLength={200} value={code} data-invalid={!!note?.error} onChange={(e) => (setCode(e.target.value), setNote(null))} />
      <Button variant="glass" className="party-join-btn" type="submit" disabled={busy || normalizeFriendCode(code).length !== FRIEND_CODE_LENGTH} busy={busy}>Add</Button>
      <p className={note?.error ? "party-join-error" : "party-join-note"} role={note?.error ? "alert" : "status"} data-shown={!!note}>{note?.text}</p>
    </form>
  );
}

type ErrorSink = (msg: string | null) => void;

function Row({ name, avatar, line, onLineClick, online, actions }: { name: string; avatar: string; line: string; onLineClick?: () => void; online?: boolean; actions: (onError: ErrorSink) => ReactNode }) {
  const [error, setError] = useState<string | null>(null);
  return (
    <li className="friends-row" data-online={online || undefined}>
      <span className="friends-face"><Avatar id={avatar} /></span>
      <span className="friends-who">
        <strong>{name}</strong>
        {onLineClick ? <button type="button" className="friends-watching-link" onClick={onLineClick}>{line}</button> : <span>{line}</span>}
      </span>
      <span className="friends-actions">{actions(setError)}</span>
      {error && <span className="friends-row-error" role="alert">{error}</span>}
    </li>
  );
}

function Act({ label, run, variant = "glass", onError }: { label: string; run: () => Promise<unknown>; variant?: "glass" | "primary"; onError: ErrorSink }) {
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);
  return (
    <Button
      variant={variant}
      size="sm"
      busy={busy}
      disabled={busy}
      onClick={() => {
        if (busyRef.current || busy) return;
        busyRef.current = true;
        setBusy(true);
        onError(null);
        run().catch((e) => onError(errorMessage(e))).finally(() => { busyRef.current = false; setBusy(false); });
      }}
    >
      {label}
    </Button>
  );
}

function FriendsMenu({ label, tip, children }: { label: string; tip?: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const phone = useFormFactor().form === "phone";
  useDismiss(open && phone, () => setOpen(false));
  const trigger = <MenuTrigger className={iconButtonClass("plain")} aria-label={label}><More size={18} /></MenuTrigger>;
  return (
    <Menu open={open} onOpenChange={setOpen}>
      {tip ? <Tip content={tip} side="top" disabled={open}>{trigger}</Tip> : trigger}
      <MenuContent className="menu menu-compact" align="end" sideOffset={6} collisionPadding={12}>
        {children}
      </MenuContent>
    </Menu>
  );
}

function MoreMenu({ entry, remove, onError }: { entry: FriendEntry; remove: boolean; onError: ErrorSink }) {
  const run = (fn: () => Promise<unknown>) => (onError(null), void fn().catch((e) => onError(errorMessage(e))));
  return (
    <FriendsMenu label={`More for ${entry.name}`}>
      {remove && <MenuItem className="menu-item" onSelect={() => run(() => friends.remove(entry.id))}><span>Remove Friend</span></MenuItem>}
      <MenuItem className="menu-item" onSelect={() => run(() => friends.block(entry.id))}><span>Block</span></MenuItem>
    </FriendsMenu>
  );
}

function FriendRow({ entry, presence }: { entry: FriendEntry; presence: FriendPresence | undefined }) {
  const party = useParty();
  const { navigate } = useNavigation();
  const mine = party && !party.knocking ? party.code : null;
  const theirs = presence?.party;
  const watching = presence?.watching;
  const openWatching = watching?.metaId ? () => (setFriendsOpen(false), navigate({ name: "detail", type: watching.type, id: watching.metaId })) : undefined;
  return (
    <Row
      name={entry.name}
      avatar={entry.avatar}
      line={friendStatus(presence)}
      onLineClick={openWatching}
      online={!!presence}
      actions={(onError) => (
        <>
          {theirs && theirs !== party?.code && <JoinButton party={theirs} onError={onError} />}
          {mine && presence && theirs !== mine && <InviteButton id={entry.id} onError={onError} />}
          <MoreMenu entry={entry} remove onError={onError} />
        </>
      )}
    />
  );
}

function JoinButton({ party, onError, onJoined }: { party: string; onError: ErrorSink; onJoined?: () => void }) {
  const { profile } = useAccount();
  if (!profile) return null;
  return <Act label="Join" variant="primary" run={() => joinParty(party, profile).then(() => { onJoined?.(); setFriendsOpen(false); })} onError={onError} />;
}

function InviteButton({ id, onError }: { id: string; onError: ErrorSink }) {
  const [state, setState] = useState<"idle" | "busy" | "sent">("idle");
  const stateRef = useRef<"idle" | "busy" | "sent">("idle");
  useEffect(() => {
    if (state !== "sent") return;
    const t = window.setTimeout(() => { stateRef.current = "idle"; setState("idle"); }, 4000);
    return () => window.clearTimeout(t);
  }, [state]);
  return (
    <Button
      variant="glass"
      size="sm"
      busy={state === "busy"}
      disabled={state !== "idle"}
      onClick={() => {
        if (stateRef.current !== "idle" || state !== "idle") return;
        stateRef.current = "busy";
        setState("busy");
        onError(null);
        friends.invite(id).then(
          () => { stateRef.current = "sent"; setState("sent"); },
          (e) => { onError(errorMessage(e)); stateRef.current = "idle"; setState("idle"); },
        );
      }}
    >
      {state === "sent" ? "Invited" : "Invite"}
    </Button>
  );
}

export function InviteRow({ name, avatar, party, onDismiss }: { name: string; avatar: string; party: string; onDismiss: () => void }) {
  return (
    <Row
      name={name}
      avatar={avatar}
      line="Invited you to a watch party"
      online
      actions={(onError) => (
        <>
          <JoinButton party={party} onError={onError} onJoined={onDismiss} />
          <Button variant="glass" size="sm" onClick={onDismiss}>Not Now</Button>
        </>
      )}
    />
  );
}
