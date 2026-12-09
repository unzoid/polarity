import { Dialog } from "@base-ui/react/dialog";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/react/menu";
import { useEffect, useRef, useState, type ElementType, type ReactNode } from "react";
import { useAccount, type FriendEntry, type FriendPresence } from "../../lib/account";
import { errorMessage } from "../../lib/errors";
import {
  formatFriendCode, friendRank, friends, friendStatus, FRIEND_CODE_LENGTH,
  joiningText, normalizeFriendCode, setFriendsOpen, useFriends, useFriendsOpen,
} from "../../lib/friends";
import { useT } from "../../lib/i18n";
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
  const t = useT();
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
          <Dialog.Title className="party-dialog-title">{t("social.friends")}</Dialog.Title>
          <FriendsBody />
          <Dialog.Close className={iconButtonClass("party")} aria-label={t("common.close")}><Close size={18} /></Dialog.Close>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export function FriendsBody({ inDialog = true }: { inDialog?: boolean }) {
  const t = useT();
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
          {t("social.friends.introDesc")}
        </Description>
        <p className="friends-fine">{t("social.friends.introFine")}</p>
        <Button variant="primary" className="party-dialog-ok" busy={busy} disabled={busy} onClick={turnOn}>{t("social.friends.turnOn")}</Button>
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
        <Section title={t("social.friends.sectionInvites")}>
          {state.invites.map((i) => <InviteRow key={i.id} name={i.name} avatar={i.avatar} party={i.party} onDismiss={() => friends.dismissInvite(i.id)} />)}
        </Section>
      )}
      {incoming.length > 0 && (
        <Section title={t("social.friends.sectionRequests")}>
          {incoming.map((e) => (
            <Row
              key={e.id}
              name={e.name}
              avatar={e.avatar}
              line={t("social.friends.wantsToBeFriends")}
              actions={(onError) => (
                <>
                  <Act label={t("social.friends.accept")} variant="primary" run={() => friends.respond(e.id, true)} onError={onError} />
                  <Act label={t("social.friends.decline")} run={() => friends.respond(e.id, false)} onError={onError} />
                  <MoreMenu entry={e} remove={false} onError={onError} />
                </>
              )}
            />
          ))}
        </Section>
      )}
      <Section title={t("social.friends")}>
        {accepted.length === 0 && <p className="friends-empty">{t("social.friends.empty")}</p>}
        {accepted.map((e) => <FriendRow key={e.id} entry={e} presence={state.presence[e.id]} />)}
      </Section>
      {sent.length > 0 && (
        <Section title={t("social.friends.sectionSent")}>
          {sent.map((e) => <Row key={e.id} name={e.name} avatar={e.avatar} line={t("social.friends.requestSentLine")} actions={(onError) => <Act label={t("social.friends.withdraw")} run={() => friends.remove(e.id)} onError={onError} />} />)}
        </Section>
      )}
      {blocked.length > 0 && (
        <Section title={t("social.friends.sectionBlocked")}>
          {blocked.map((e) => <Row key={e.id} name={e.name} avatar={e.avatar} line={t("social.friends.sectionBlocked")} actions={(onError) => <Act label={t("social.friends.unblock")} run={() => friends.unblock(e.id)} onError={onError} />} />)}
        </Section>
      )}
      <p className="party-join-note" role="status" data-shown={!!joinNote}>{joinNote}</p>
      {inDialog && (
        <button type="button" className="friends-settings-link" onClick={() => (setFriendsOpen(false), openSettings("account"))}>
          {t("social.friends.privacyLink")}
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
  const t = useT();
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const timer = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const copy = () => {
    void navigator.clipboard.writeText(t("social.friends.copyMessage", { code: formatFriendCode(code) })).then(() => {
      setCopied(true);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setCopied(false), 1800);
    });
  };
  return (
    <>
      <div className="friends-code-row">
        <div>
          <span className="party-kicker">{t("social.friends.yourCode")}</span>
          <div className="friends-code tabular" aria-label={t("social.friends.codeAria", { code: code.split("").join(" ") })}>{formatFriendCode(code)}</div>
        </div>
        <div className="friends-code-actions">
          <Tip content={copied ? t("common.copied") : t("social.copyCode")} closeOnPress={false} side="top">
            <button type="button" className={iconButtonClass("plain")} aria-label={copied ? t("common.copied") : t("social.copyCode")} onClick={copy}>
              <SwapIcon state={copied ? "copied" : "copy"}>{copied ? <Check size={18} /> : <Copy size={18} />}</SwapIcon>
            </button>
          </Tip>
          <FriendsMenu label={t("social.friends.codeOptions")} tip={t("social.friends.codeOptions")}>
            <MenuItem className="menu-item" onSelect={() => (setError(null), void friends.newCode().catch((e) => setError(errorMessage(e))))}>
              <span>{t("social.friends.newCode")}</span>
            </MenuItem>
          </FriendsMenu>
        </div>
      </div>
      {error && <p className="friends-code-error" role="alert">{error}</p>}
    </>
  );
}

function AddFriend() {
  const t = useT();
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<{ text: string; error: boolean } | null>(null);
  const addedMessage = (r: "sent" | "accepted" | "already" | "blocked") => {
    switch (r) {
      case "sent": return t("social.friends.addedSent");
      case "accepted": return t("social.friends.addedAccepted");
      case "already": return t("social.friends.addedAlready");
      case "blocked": return t("social.friends.addedBlocked");
    }
  };
  const submit = () => {
    if (busy) return;
    setBusy(true);
    setNote(null);
    friends.add(code).then(
      (r) => (setBusy(false), setCode(""), setNote({ text: addedMessage(r), error: false })),
      (e) => (setBusy(false), setNote({ text: errorMessage(e), error: true })),
    );
  };
  return (
    <form className="party-join friends-add" onSubmit={(e) => (e.preventDefault(), submit())}>
      <input className="party-join-input tabular" aria-label={t("social.friendCode")} placeholder={t("social.friends.codePlaceholder")} autoComplete="off" spellCheck={false} maxLength={200} value={code} data-invalid={!!note?.error} onChange={(e) => (setCode(e.target.value), setNote(null))} />
      <Button variant="glass" className="party-join-btn" type="submit" disabled={busy || normalizeFriendCode(code).length !== FRIEND_CODE_LENGTH} busy={busy}>{t("common.add")}</Button>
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
  const t = useT();
  const run = (fn: () => Promise<unknown>) => (onError(null), void fn().catch((e) => onError(errorMessage(e))));
  return (
    <FriendsMenu label={t("social.friends.moreFor", { name: entry.name })}>
      {remove && <MenuItem className="menu-item" onSelect={() => run(() => friends.remove(entry.id))}><span>{t("social.friends.removeFriend")}</span></MenuItem>}
      <MenuItem className="menu-item" onSelect={() => run(() => friends.block(entry.id))}><span>{t("social.friends.block")}</span></MenuItem>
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
  const t = useT();
  const { profile } = useAccount();
  if (!profile) return null;
  return <Act label={t("social.party.joinButton")} variant="primary" run={() => joinParty(party, profile).then(() => { onJoined?.(); setFriendsOpen(false); })} onError={onError} />;
}

function InviteButton({ id, onError }: { id: string; onError: ErrorSink }) {
  const t = useT();
  const [state, setState] = useState<"idle" | "busy" | "sent">("idle");
  const stateRef = useRef<"idle" | "busy" | "sent">("idle");
  useEffect(() => {
    if (state !== "sent") return;
    const timer = window.setTimeout(() => { stateRef.current = "idle"; setState("idle"); }, 4000);
    return () => window.clearTimeout(timer);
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
      {state === "sent" ? t("social.friends.invited") : t("social.friends.invite")}
    </Button>
  );
}

export function InviteRow({ name, avatar, party, onDismiss }: { name: string; avatar: string; party: string; onDismiss: () => void }) {
  const t = useT();
  return (
    <Row
      name={name}
      avatar={avatar}
      line={t("social.friends.invitedRowLine")}
      online
      actions={(onError) => (
        <>
          <JoinButton party={party} onError={onError} onJoined={onDismiss} />
          <Button variant="glass" size="sm" onClick={onDismiss}>{t("social.friends.notNow")}</Button>
        </>
      )}
    />
  );
}
