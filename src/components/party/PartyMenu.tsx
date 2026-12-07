import { useEffect, useRef, useState, type ReactNode } from "react";
import { errorMessage } from "../../lib/errors";
import { formatTime } from "../../lib/format";
import { friends, useFriends } from "../../lib/friends";
import { useMeta } from "../../lib/net";
import { expectedPosition, leaveParty, setQuiet, syncEveryone, syncNow, type PartyState } from "../../lib/party";
import { Avatar } from "../Avatar";
import { ChevronLeft, ChevronRight, Lock, LogIcon, Pause, Play, Power, Settings, SignOut } from "../icons";
import { PartyChatPanel, PartySwitchRow, ruleRows, useConfirmEndParty, useCopyPartyLog, usePartyStreamNav } from "../shared/party";
import { Button } from "../ui/Button";
import { FitHeight, backOnEscape, useViewSlide } from "../ViewStack";
import { PartyCodeChip, PartyInvite, PartyMembers } from "./PartyUI";

export { ruleRows };

export function PartyMenu({ party, onClose }: { party: PartyState; onClose?: () => void }) {
  const [page, setPage] = useState<"room" | "settings">("room");
  const slide = useViewSlide(true, page, "room");
  const pageRef = useRef<HTMLDivElement>(null);
  const turned = useRef(false);
  useEffect(() => {
    if (turned.current) pageRef.current?.querySelector<HTMLElement>(page === "room" ? ".party-menu-settings" : ".party-menu-back")?.focus({ preventScroll: true });
  }, [page]);
  const go = (to: typeof page) => ((turned.current = true), setPage(to));
  return (
    <FitHeight>
      <div key={page} ref={pageRef} className="party-menu" data-page={page} data-slide={slide} onKeyDown={page === "settings" ? backOnEscape(() => go("room")) : undefined}>
        {page === "room" ? <PartyMenuRoom party={party} onClose={onClose} settings={() => go("settings")} /> : <PartyMenuSettings party={party} back={() => go("room")} />}
      </div>
    </FitHeight>
  );
}

function PartyMenuRoom({ party, onClose, settings }: { party: PartyState; onClose?: () => void; settings: () => void }) {
  const host = party.hostId === party.me;
  const on = ruleRows(party.rules).filter((r) => r.checked).length;
  return (
    <>
      {party.playback?.media && (
        <div className="party-menu-hero">
          <PartyNowPlaying party={party} backdrop />
          <PartyStreamButtons party={party} onGo={onClose} />
        </div>
      )}
      <section className="party-menu-section" aria-label="Members">
        <h3 className="party-kicker">Watching · {party.members.length}</h3>
        <PartyMembers party={party} />
      </section>
      <section className="party-menu-section" aria-label="Invite">
        <PartyCodeChip party={party} />
        <PartyInviteFriends party={party} />
      </section>
      <section className="party-menu-section" aria-label="Reactions and chat">
        <PartyChatPanel party={party} variant="menu" />
      </section>
      <section className="party-menu-section party-menu-rows">
        <button className="party-menu-row party-menu-settings" onClick={settings}>
          <Settings size={18} />
          <span>Party Settings</span>
          {host && <span className="party-menu-row-detail">{on} on</span>}
          <ChevronRight size={16} aria-hidden />
        </button>
        <button className="party-menu-row party-menu-leave" onClick={leaveParty}>
          <SignOut size={18} />
          <span>Leave Party</span>
        </button>
      </section>
    </>
  );
}

function PartyMenuSettings({ party, back }: { party: PartyState; back: () => void }) {
  const host = party.hostId === party.me;
  return (
    <>
      <button className="party-menu-back pressable" onClick={back}>
        <ChevronLeft size={18} strokeWidth={2.25} /> Watch Party
      </button>
      <section className="party-menu-group">
        <h3 className="party-kicker">Sound</h3>
        <PartySwitchRow label="Mute party sounds" caption="No chimes or join and leave notices" checked={party.quiet} onChange={setQuiet} />
      </section>
      {host && (
        <section className="party-menu-group">
          <h3 className="party-kicker">Host controls</h3>
          <PartyRuleSwitches party={party} />
        </section>
      )}
      <section className="party-menu-section">
        <div className="party-buttons"><PartyFooterButtons host={host} /></div>
      </section>
    </>
  );
}

export function PartyRoomPane({ party, onGo, now, autoFocus }: { party: PartyState; onGo?: () => void; now?: boolean; autoFocus?: boolean }) {
  const host = party.hostId === party.me;
  return (
    <div className="party-column">
      {now && party.playback?.media && <section><PartyNowPlaying party={party} /></section>}
      <section>
        <PartyInvite party={party} leave={false} autoFocus={autoFocus} />
        <PartyInviteFriends party={party} />
      </section>
      <section aria-label="Members">
        <h3 className="party-kicker">Watching · {party.members.length}</h3>
        <PartyMembers party={party} />
      </section>
      <section aria-label="Reactions and chat">
        <PartyChatPanel party={party} variant="menu" />
      </section>
      <section>
        <div className="party-buttons">
          <PartyStreamButtons party={party} onGo={onGo} />
          {host && party.playback && <Button variant="glass" onClick={() => syncEveryone()}>Sync everyone</Button>}
          <Button variant="glass" onClick={leaveParty}>Leave Party</Button>
        </div>
      </section>
    </div>
  );
}

export function PartyInviteFriends({ party }: { party: PartyState }) {
  const { entries, presence } = useFriends();
  const [sent, setSent] = useState<Record<string, "busy" | "sent">>({});
  const sentRef = useRef<Record<string, "busy" | "sent">>({});
  const [error, setError] = useState<string | null>(null);
  if (party.knocking) return null;
  const invitees = entries.filter((e) => e.state === "accepted" && !!presence[e.id] && presence[e.id]?.party !== party.code);
  if (!invitees.length) return null;

  const clearId = (id: string) => {
    delete sentRef.current[id];
    setSent(({ [id]: _, ...rest }) => rest);
  };
  const inviteOne = (id: string) => {
    if (sentRef.current[id]) return;
    sentRef.current[id] = "busy";
    setError(null);
    setSent((s) => ({ ...s, [id]: "busy" }));
    friends.invite(id).then(
      () => {
        sentRef.current[id] = "sent";
        setSent((s) => ({ ...s, [id]: "sent" }));
        window.setTimeout(() => clearId(id), 4000);
      },
      (e) => {
        setError(errorMessage(e));
        clearId(id);
      },
    );
  };

  return (
    <div className="party-invite-friends">
      <h4 className="party-kicker">Invite online friends</h4>
      <ul className="party-invite-list">
        {invitees.map((f) => {
          const st = sent[f.id];
          return (
            <li key={f.id} className="party-invite-row">
              <Avatar id={f.avatar} className="party-invite-avatar" />
              <span className="party-invite-name">{f.name}</span>
              <Button variant="glass" size="sm" busy={st === "busy"} disabled={st === "busy" || st === "sent"} onClick={() => inviteOne(f.id)}>
                {st === "sent" ? "Invited" : "Invite"}
              </Button>
            </li>
          );
        })}
      </ul>
      {error && <p className="party-join-error" role="alert">{error}</p>}
    </div>
  );
}

export function PartySettingsPane({ party, link }: { party: PartyState; link?: ReactNode }) {
  const host = party.hostId === party.me;
  return (
    <div className="party-column">
      <section>
        <PartySwitchRow label="Mute party sounds" caption="No chimes or join and leave notices" checked={party.quiet} onChange={setQuiet} />
        {host && <PartyRuleSwitches party={party} />}
      </section>
      {link && (
        <section>
          <h3 className="party-kicker">Watch a link</h3>
          {link}
        </section>
      )}
      <section>
        <div className="party-buttons party-buttons-pair"><PartyFooterButtons host={host} /></div>
      </section>
    </div>
  );
}

function PartyNowPlaying({ party, backdrop }: { party: PartyState; backdrop?: boolean }) {
  const media = party.playback?.media;
  const { data: meta } = useMeta(media?.type ?? "movie", media?.metaId ?? "", !!media);
  const pb = party.playback;
  const [, tick] = useState(0);
  const running = !!pb && !pb.paused && !pb.held;
  useEffect(() => {
    if (!running) return;
    const t = window.setInterval(() => tick((n) => n + 1), 1000);
    return () => window.clearInterval(t);
  }, [running]);
  if (!media || !pb) return null;
  const paused = pb.paused || pb.held;
  const label = media.label?.replace(/\bS(\d+):E(\d+)\b/, "S$1 E$2");
  return (
    <div className="party-now">
      {backdrop && meta?.poster && <img className="party-now-backdrop" src={meta.poster} alt="" aria-hidden draggable={false} />}
      <div className="party-now-poster" aria-hidden>{meta?.poster && <img src={meta.poster} alt="" draggable={false} />}</div>
      <div className="party-now-text">
        <span className="party-kicker">Now playing</span>
        <span className="party-now-title">{meta?.name ?? label ?? "Something"}</span>
        {label && meta?.name && media.type === "series" && <span className="party-now-detail">{label}</span>}
        <span className="party-now-detail tabular">
          {paused ? <Pause size={12} /> : <Play size={12} fill="currentColor" />}
          {paused ? "Paused" : "Playing"} · {formatTime(expectedPosition(pb))}
        </span>
      </div>
    </div>
  );
}

function PartyStreamButtons({ party, onGo }: { party: PartyState; onGo?: () => void }) {
  const { media, onRoomVideo, go, confirm } = usePartyStreamNav(party, onGo);
  if (!media) return null;
  return (
    <>
      <div className="party-buttons party-stream">
        {onRoomVideo ? (
          <Button variant="glass" onClick={syncNow}>Sync Now</Button>
        ) : (
          <Button variant="primary" onClick={go}><Play size={16} fill="currentColor" /> Go to the Current Stream</Button>
        )}
      </div>
      {confirm}
    </>
  );
}

const PartyRuleSwitches = ({ party }: { party: PartyState }) => (
  <>
    {ruleRows(party.rules).map((r) => (
      <PartySwitchRow key={r.label} label={r.label} caption={r.caption} checked={r.checked} onChange={r.set} icon={r.label === "Lock party" && r.checked ? <Lock size={14} /> : undefined} />
    ))}
  </>
);

function PartyFooterButtons({ host }: { host: boolean }) {
  const { copied, copy } = useCopyPartyLog();
  const end = useConfirmEndParty();
  return (
    <>
      <Button variant="glass" onClick={() => void copy()}>
        <LogIcon size={16} />
        {copied === "yes" ? "Copied" : copied === "no" ? "Couldn't copy" : "Copy Party Log"}
      </Button>
      {host && (
        <Button variant="glass" className="party-end" onClick={end.press} aria-live="polite">
          <Power size={16} />
          {end.confirm ? "End for Everyone?" : "End Party"}
        </Button>
      )}
    </>
  );
}
