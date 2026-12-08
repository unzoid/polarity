import { useEffect, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { linkHasKey } from "../lib/account";
import { api } from "../lib/api";
import { clearLinkNote, confirmAddon, dismissAddonOffer, showLinkNote, useAddonOffer, useLinkNote, type AddonOffer } from "../lib/deepLink";
import { useT } from "../lib/i18n";
import { keys } from "../lib/net";
import { useLayer, usePresence } from "../lib/ui";
import { useKeyGate } from "./settings/KeyWarning";
import { Button } from "./ui/Button";
import { TOAST_OUT_MS, Toast } from "./ui/Toast";

const NOTE_MS = 8000;
const INSTALL_ARM_MS = 1000;

export function StremioLinks({ tv }: { tv: boolean }) {
  const offer = useAddonOffer();
  return (
    <>
      {offer && <OfferCard key={offer.id} offer={offer} />}
      <LinkNote tv={tv} />
    </>
  );
}

function OfferCard({ offer }: { offer: AddonOffer }) {
  const t = useT();
  const qc = useQueryClient();
  const gate = useKeyGate();
  const root = useRef<HTMLDivElement>(null);
  useLayer(root, true, dismissAddonOffer);
  const [armed, setArmed] = useState(false);
  const asking = offer.step === "confirm";
  useEffect(() => {
    if (!asking) return;
    const timer = setTimeout(() => setArmed(true), INSTALL_ARM_MS);
    return () => clearTimeout(timer);
  }, [asking]);
  const install = () =>
    void confirmAddon(offer.id, { preview: api.previewAddon, install: api.installAddon }).then((name) => {
      if (!name) return;
      void qc.invalidateQueries({ queryKey: keys.addons });
      void qc.invalidateQueries({ queryKey: keys.streamsAll });
      showLinkNote(t("common.addonOffer.installed", { name }));
    });
  const title = offer.step === "error" ? t("common.addonOffer.readError") : offer.step === "loading" ? t("common.addonOffer.reading") : t("common.addonOffer.installConfirm", { name: offer.name });
  return (
    <div className="party-link-confirm" role="dialog" aria-modal="true" aria-labelledby="addon-offer-title" ref={root} tabIndex={-1} data-layer data-nav-scope data-testid="addon-offer">
      <div className="party-link-card">
        <h2 id="addon-offer-title" className="t-title2">{title}</h2>
        {(offer.step === "confirm" || offer.step === "installing") && offer.description && <p className="t-callout">{offer.description}</p>}
        {offer.step === "error" && <p className="t-callout" role="alert">{offer.error}</p>}
        <p className="t-callout">{t("common.addonOffer.trustNotice")}</p>
        <p className="party-link-url" data-testid="addon-offer-url">{offer.manifestUrl}</p>
        {gate.warning}
        <div className="player-status-actions">
          <Button variant="glass" onClick={dismissAddonOffer} autoFocus>{offer.step === "error" ? t("common.close") : t("common.cancel")}</Button>
          {offer.step !== "error" && (
            <Button variant="primary" onClick={() => gate.guard(linkHasKey(offer.manifestUrl) ? "link" : null, install)} disabled={!asking || !armed}>
              {offer.step === "installing" ? t("common.addonOffer.installing") : t("common.addonOffer.install")}
            </Button>
          )}
        </div>
      </div>
    </div>
  );
}

function LinkNote({ tv }: { tv: boolean }) {
  const note = useLinkNote();
  useEffect(() => {
    if (!note) return;
    const t = setTimeout(() => clearLinkNote(note.id), NOTE_MS);
    return () => clearTimeout(t);
  }, [note]);
  const { shown, leaving } = usePresence(note, TOAST_OUT_MS);
  if (!shown) return null;
  return (
    <Toast variant={tv ? "tv" : undefined} lines leaving={leaving} data-kind="link-note">
      <span>{shown.text}</span>
    </Toast>
  );
}
