import { Button } from "../ui/Button";
import { PartyConfirmModal } from "../shared/party";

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
