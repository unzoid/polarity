import { Button } from "../ui/Button";
import { BusyLabel } from "../BusyLabel";
import { confirmTogether, dismissTogether, useTogether } from "../../lib/party";
import { formatTime } from "../../lib/format";
import { useT } from "../../lib/i18n";
import { PartyConfirmModal, usePartySurface } from "../shared/party";

export function TogetherOffer() {
  const t = useT();
  const offer = useTogether();
  usePartySurface("together", !!offer);
  if (!offer) return null;
  return (
    <PartyConfirmModal titleId="party-together-title" title={offer.error ? t("social.party.togetherErrorTitle") : t("social.party.togetherTitle")} onEscape={dismissTogether}>
      {offer.name && (
        <p className="t-callout party-together-name" data-testid="party-together-name">
          “{offer.name}”
        </p>
      )}
      <p className="t-callout">
        {offer.inParty ? t("social.party.togetherInPartyPrompt") : t("social.party.togetherStartPrompt")}
      </p>
      <p className="party-link-url" data-testid="party-link-url">
        {offer.url}
      </p>
      <p className="t-callout" role={offer.error ? "alert" : undefined} data-testid="party-together-note">
        {offer.error ?? (offer.at > 0 ? t("social.party.togetherStartsAt", { time: formatTime(offer.at) }) : t("social.party.togetherPlaysFromAddress"))}
      </p>
      <div className="player-status-actions">
        <Button variant={offer.error ? "primary" : "glass"} onClick={dismissTogether} autoFocus={!!offer.error}>
          {offer.error ? t("common.ok") : t("common.cancel")}
        </Button>
        {!offer.error && (
          <Button variant="primary" onClick={() => confirmTogether()} disabled={offer.busy} aria-busy={offer.busy} autoFocus>
            <BusyLabel busy={!!offer.busy}>{t("social.party.watchTogetherButton")}</BusyLabel>
          </Button>
        )}
      </div>
    </PartyConfirmModal>
  );
}
