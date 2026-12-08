import { useEffect } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button } from "../ui/Button";
import { api } from "../../lib/api";
import { useT } from "../../lib/i18n";
import { keys } from "../../lib/net";
import { usePrefs } from "../../lib/settings";
import {
  answerJoinRequest,
  confirmLinkJoin,
  dismissLinkJoin,
  getParty,
  leaveParty,
  refreshJoinDesk,
  runJoinDesk,
  useJoinDesk,
  useLinkJoin,
  useParty,
} from "../../lib/party";
import { PartyConfirmModal, usePartySurface } from "../shared/party";

export function DiscordJoin() {
  const t = useT();
  const party = useParty();
  const { discordPresence, discordJoin } = usePrefs();
  const { data: discord } = useQuery({ queryKey: keys.discord, queryFn: api.discordAvailable, staleTime: Infinity });
  const code = party && !party.knocking && discord && discordPresence !== "off" ? party.code : null;
  useEffect(() => runJoinDesk(code, discordJoin), [code, discordJoin]);
  useEffect(() => refreshJoinDesk(), [party?.rules.locked]);
  useEffect(() => () => runJoinDesk(null, "nobody"), []);

  const { requests } = useJoinDesk();
  const join = useLinkJoin();
  const request = requests[0];
  usePartySurface("discord", !!request || !!join);

  if (request) {
    const more = requests.length - 1;
    return (
      <PartyConfirmModal key={request.id} titleId="party-discord-title" title={t("social.party.discord.wantsToJoin", { name: request.name })} onEscape={() => answerJoinRequest(request.id, false)}>
        <p className="t-callout">
          {more > 0 ? t("social.party.discord.askedWithMore", { count: more }) : t("social.party.discord.askedFromProfile")}
        </p>
        <div className="player-status-actions">
          <Button variant="glass" onClick={() => answerJoinRequest(request.id, false)}>
            {t("social.friends.decline")}
          </Button>
          <Button variant="primary" onClick={() => answerJoinRequest(request.id, true)} autoFocus>
            {t("social.party.discord.allow")}
          </Button>
        </div>
      </PartyConfirmModal>
    );
  }
  if (join?.progress === "confirm") {
    return (
      <PartyConfirmModal key={join.id} titleId="party-discord-title" title={t("social.party.discord.joinConfirmTitle")} onEscape={dismissLinkJoin}>
        <p className="t-callout">
          {t("social.party.discord.joinConfirmBody", { name: join.name ?? "" })}
        </p>
        <div className="player-status-actions">
          <Button variant="glass" onClick={dismissLinkJoin}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={confirmLinkJoin} autoFocus>
            {t("social.party.discord.askToJoin")}
          </Button>
        </div>
      </PartyConfirmModal>
    );
  }
  if (join) {
    const cancel = () => {
      if (!join.error && join.progress === "joining" && getParty()?.knocking) leaveParty();
      dismissLinkJoin();
    };
    const progressText =
      join.progress === "asking"
        ? t("social.party.discord.progressAsking")
        : join.progress === "waiting"
          ? t("social.party.waitingHost")
          : t("social.party.discord.progressJoining");
    return (
      <PartyConfirmModal key={join.id} titleId="party-discord-title" title={join.error ? t("social.party.discord.couldntJoinTitle") : t("social.party.discord.joiningTitle")} onEscape={cancel}>
        <p className="t-callout" role="status" data-testid="party-discord-status">
          {join.error ?? progressText}
        </p>
        <div className="player-status-actions">
          <Button variant={join.error ? "primary" : "glass"} onClick={cancel} autoFocus>
            {join.error ? t("common.ok") : t("common.cancel")}
          </Button>
        </div>
      </PartyConfirmModal>
    );
  }
  return null;
}
