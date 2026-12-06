import { useEffect, useRef } from "react";
import { PartyRoomPane, PartySettingsPane } from "../components/party/PartyMenu";
import { setPartyMenuOpen, useParty } from "../lib/party";
import { useBack, useFocusTrap } from "./shell";

export function TvPartyMenu() {
  const party = useParty();
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  const close = () => setPartyMenuOpen(false);
  useBack(true, close);
  useEffect(() => {
    if (!party) close();
  }, [party]);
  if (!party) return null;
  return (
    <div className="tv-panel tv-sources tv-party" ref={ref} tabIndex={-1} data-nav-scope role="dialog" aria-label="Watch party">
      <header className="tv-sources-head">
        <h2 className="tv-heading">Watch Party</h2>
      </header>
      <div className="tv-party-body" data-nav-scroll="center">
        <PartyRoomPane party={party} onGo={close} now />
        <PartySettingsPane party={party} />
      </div>
    </div>
  );
}
