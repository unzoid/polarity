import { useEffect } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button } from "../ui/Button";
import { api } from "../../lib/api";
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

const PROGRESS = { asking: "Asking to join…", waiting: "Waiting for the host to let you in…", joining: "Joining…" } as const;

export function DiscordJoin() {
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
      <PartyConfirmModal key={request.id} titleId="party-discord-title" title={`${request.name} wants to join`} onEscape={() => answerJoinRequest(request.id, false)}>
        <p className="t-callout">
          Asked from Join on your Discord profile.{more > 0 && ` ${more} more waiting.`}
        </p>
        <div className="player-status-actions">
          <Button variant="glass" onClick={() => answerJoinRequest(request.id, false)}>
            Decline
          </Button>
          <Button variant="primary" onClick={() => answerJoinRequest(request.id, true)} autoFocus>
            Allow
          </Button>
        </div>
      </PartyConfirmModal>
    );
  }
  if (join?.progress === "confirm") {
    return (
      <PartyConfirmModal key={join.id} titleId="party-discord-title" title="Join a watch party?" onEscape={dismissLinkJoin}>
        <p className="t-callout">
          Discord or a link asks to join someone's watch party for you. The host sees your profile name, {join.name ?? ""}, and decides whether to let you in.
        </p>
        <div className="player-status-actions">
          <Button variant="glass" onClick={dismissLinkJoin}>
            Cancel
          </Button>
          <Button variant="primary" onClick={confirmLinkJoin} autoFocus>
            Ask to Join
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
    return (
      <PartyConfirmModal key={join.id} titleId="party-discord-title" title={join.error ? "Couldn't join the watch party" : "Joining a Watch Party"} onEscape={cancel}>
        <p className="t-callout" role="status" data-testid="party-discord-status">
          {join.error ?? PROGRESS[join.progress]}
        </p>
        <div className="player-status-actions">
          <Button variant={join.error ? "primary" : "glass"} onClick={cancel} autoFocus>
            {join.error ? "OK" : "Cancel"}
          </Button>
        </div>
      </PartyConfirmModal>
    );
  }
  return null;
}
