import { Button } from "../ui/Button";
import { BusyLabel } from "../BusyLabel";
import { confirmTogether, dismissTogether, useTogether } from "../../lib/party";
import { formatTime } from "../../lib/format";
import { PartyConfirmModal, usePartySurface } from "../shared/party";

export function TogetherOffer() {
  const offer = useTogether();
  usePartySurface("together", !!offer);
  if (!offer) return null;
  return (
    <PartyConfirmModal titleId="party-together-title" title={offer.error ? "Couldn't watch together" : "Watch together?"} onEscape={dismissTogether}>
      {offer.name && (
        <p className="t-callout party-together-name" data-testid="party-together-name">
          “{offer.name}”
        </p>
      )}
      <p className="t-callout">
        {offer.inParty ? "Your browser asks to put this on for everyone in your party:" : "Your browser asks to start a watch party with this video:"}
      </p>
      <p className="party-link-url" data-testid="party-link-url">
        {offer.url}
      </p>
      <p className="t-callout" role={offer.error ? "alert" : undefined} data-testid="party-together-note">
        {offer.error ?? (offer.at > 0 ? `It starts at ${formatTime(offer.at)}, where you were.` : "Everyone who joins plays it from this address.")}
      </p>
      <div className="player-status-actions">
        <Button variant={offer.error ? "primary" : "glass"} onClick={dismissTogether} autoFocus={!!offer.error}>
          {offer.error ? "OK" : "Cancel"}
        </Button>
        {!offer.error && (
          <Button variant="primary" onClick={() => confirmTogether()} disabled={offer.busy} aria-busy={offer.busy} autoFocus>
            <BusyLabel busy={!!offer.busy}>Watch Together</BusyLabel>
          </Button>
        )}
      </div>
    </PartyConfirmModal>
  );
}
