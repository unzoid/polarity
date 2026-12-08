import "./deskParty.css";
import { memo, type ReactNode } from "react";
import { Check, Copy, FileText, LogOut, Play, Power, RefreshCw, Users } from "lucide-react";
import { PartyInviteFriends } from "../components/party/PartyMenu";
import { PartyMembers, roomTrouble, useInviteCopy } from "../components/party/PartyUI";
import { PartyChatPanel, PartyCodeField, PartyLinkField, PartySwitchRow, ruleRows, useConfirmEndParty, useCopyPartyLog, usePartyStreamNav } from "../components/shared/party";
import { useT } from "../lib/i18n";
import { leaveParty, setQuiet, syncEveryone, syncNow, type Member, type PartyState } from "../lib/party";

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
  const t = useT();
  return (
    <div className="dk-pp">
      <section className="dk-pp-sec dk-pp-intro">
        <p className="dk-pp-lede">
          {onStart ? t("social.party.startLede") : t("social.party.localFileLede")}
        </p>
        {onStart && <button type="button" className="dk-pp-primary" onClick={onStart}>{t("social.party.startButton")}</button>}
      </section>
      <section className="dk-pp-sec">
        <h3 className="dk-pp-heading">{t("social.party.joinWithCodeHeading")}</h3>
        <PartyCodeField me={me} variant="desk" />
      </section>
      {link && (
        <section className="dk-pp-sec">
          <h3 className="dk-pp-heading">{t("social.party.watchALink")}</h3>
          <PartyLinkField me={me} onDone={onClose} variant="desk" />
        </section>
      )}
    </div>
  );
}

function Room({ party, me, link, onClose }: { party: PartyState; me: Me; link: boolean; onClose: () => void }) {
  const t = useT();
  const host = party.hostId === party.me;
  const { media, onRoomVideo, go, confirm } = usePartyStreamNav(party, onClose);
  const { copied, copy } = useCopyPartyLog();
  const end = useConfirmEndParty();

  return (
    <div className="dk-pp">
      <Invite party={party} />
      <section className="dk-pp-sec" aria-label={t("social.party.membersAria")}>
        <h3 className="dk-pp-heading">{t("social.party.statusWatching")} <span className="dk-pp-count tabular">{party.members.length}</span></h3>
        <div className="dk-pp-members"><PartyMembers party={party} /></div>
      </section>
      {!party.knocking && (
        <section className="dk-pp-sec" aria-label={t("social.party.reactionsAndChatAria")}>
          <h3 className="dk-pp-heading">{t("social.party.chatHeading")}</h3>
          <PartyChatPanel party={party} variant="desk" />
        </section>
      )}
      <section className="dk-pp-sec dk-pp-rows" aria-label={t("social.party.playbackAria")}>
        {media && (onRoomVideo ? <Row icon={<RefreshCw />} label={t("social.party.syncNowLower")} detail={t("social.party.syncNowDetail")} onClick={syncNow} /> : <Row icon={<Play />} label={t("social.party.goToCurrentStream")} detail={media.label} onClick={go} />)}
        {host && party.playback && <Row icon={<Users />} label={t("social.party.syncEveryone")} detail={t("social.party.syncEveryoneDetail")} onClick={() => syncEveryone()} />}
        <Row icon={<LogOut />} label={t("social.party.leavePartyLower")} onClick={leaveParty} />
      </section>
      <section className="dk-pp-sec" aria-label={t("social.party.roomSettings")}>
        <h3 className="dk-pp-heading">{host ? t("social.party.roomSettings") : t("social.party.soundHeading")}</h3>
        <PartySwitchRow desk label={t("social.party.muteSounds")} caption={t("social.party.muteSoundsCaption")} checked={party.quiet} onChange={setQuiet} />
        {host && ruleRows(party.rules).map((r) => <PartySwitchRow key={r.id} desk label={r.label} caption={r.caption} checked={r.checked} onChange={r.set} />)}
      </section>
      {link && (
        <section className="dk-pp-sec">
          <h3 className="dk-pp-heading">{t("social.party.watchALink")}</h3>
          <PartyLinkField me={me} onDone={onClose} variant="desk" />
        </section>
      )}
      <section className="dk-pp-sec dk-pp-rows dk-pp-quiet">
        <Row icon={<FileText />} label={copied === "yes" ? t("common.copied") : copied === "no" ? t("common.couldntCopy") : t("social.party.copyLogLower")} onClick={() => void copy()} />
        {host && (
          <span aria-live="polite">
            <Row icon={<Power />} tone="danger" label={end.confirm ? t("social.party.endForEveryoneLower") : t("social.party.endPartyLower")} detail={end.confirm ? t("social.party.pressAgainToEnd") : undefined} onClick={end.press} />
          </span>
        )}
      </section>
      {confirm}
    </div>
  );
}

function Invite({ party }: { party: PartyState }) {
  const t = useT();
  const { copied, copy } = useInviteCopy(party);
  const trouble = roomTrouble(party);
  return (
    <section className="dk-pp-sec dk-pp-invite" aria-label={t("social.friends.invite")}>
      <span className="dk-pp-label">{t("social.party.codeLabel")}</span>
      <div className="dk-pp-code-row">
        <span className="dk-pp-code tabular" aria-label={t("social.party.codeAria", { code: party.code.split("").join(" ") })}>{party.code}</span>
        <button type="button" className="dk-pp-pill" data-copied={copied || undefined} autoFocus onClick={copy}>
          <span className="dk-pp-swap" data-shown={!copied}><Copy aria-hidden /> {t("social.party.copyInviteLower")}</span>
          <span className="dk-pp-swap" data-shown={copied} aria-hidden={!copied}><Check aria-hidden /> {t("common.copied")}</span>
        </button>
      </div>
      <p className="dk-pp-note" data-trouble={!!trouble || undefined}>{trouble ?? t("social.party.codeHint")}</p>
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
