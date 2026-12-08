import { Dialog } from "@base-ui/react/dialog";
import { Suspense, useEffect, useRef, useState } from "react";
import { setPinAsker, type PinAnswer, type PinRequest } from "../../lib/account/unlock";
import { useT } from "../../lib/i18n";
import { canPreloadChunks, lazyNamed, useFormFactor, whenIdle } from "../../lib/ui";
import { useDismiss } from "../../lib/ui/dismiss";
import { useTvMode } from "../../tv/tvMode";
import { Avatar } from "../Avatar";
import { Lock } from "../icons";
import { FamilyTray } from "../settings/FamilyTray";
import { Button } from "../ui/Button";

const PinFlow = lazyNamed(() => import("./PinFlow"), "PinFlow");
type Pending = { id: number; request: PinRequest; resolve: (a: PinAnswer) => void };
let asked = 0;

export function PinHost() {
  const t = useT();
  const [pending, setPending] = useState<Pending | null>(null);
  const current = useRef<Pending | null>(null);
  const tv = useTvMode();

  useEffect(() => {
    if (!canPreloadChunks()) return;
    let cancelIdle: (() => void) | undefined;
    const t = window.setTimeout(() => { cancelIdle = whenIdle(() => void PinFlow.preload().catch(() => {}), 5000); }, 6000);
    return () => { window.clearTimeout(t); cancelIdle?.(); };
  }, []);

  useEffect(() => {
    const unregister = setPinAsker((request) => new Promise<PinAnswer>((resolve) => {
      current.current?.resolve(null);
      const next = { id: ++asked, request, resolve };
      current.current = next;
      setPending(next);
    }));
    return () => {
      unregister();
      const p = current.current;
      current.current = null;
      p?.resolve(null);
    };
  }, []);

  const finish = (answer: PinAnswer, id?: number) => {
    const p = current.current;
    if (!p || (id !== undefined && p.id !== id)) return;
    current.current = null;
    setPending(null);
    p.resolve(answer);
  };

  const pendingId = pending?.id;
  const tray = useFormFactor().form === "phone" && !tv;
  useDismiss(!!pending && !tray, () => finish(null, pendingId));

  const request = pending?.request;
  const lastRequest = useRef(request);
  if (request) lastRequest.current = request;
  const shown = request ?? lastRequest.current;
  const whoOf = (r?: PinRequest) => (r?.kind === "check" && r.profiles.length === 1 ? r.profiles[0] : null);
  const flow = pending && (
    <Suspense fallback={null}>
      <PinFlow key={pending.id} request={pending.request} onDone={(answer) => finish(answer, pending.id)} />
    </Suspense>
  );

  if (tray) {
    const shownWho = whoOf(shown);
    return (
      <FamilyTray
        open={!!pending} onClose={() => finish(null, pendingId)} title={shown?.title ?? ""} stepKey={String(pending?.id ?? "pin")}
        heroIcon={shownWho ? <Avatar id={shownWho.avatar} className="ft-pin-avatar" /> : <span className="ft-pin-lock"><Lock size={20} /></span>}
      >
        {shown?.text && <p className="ft-desc">{shown.text}</p>}
        <div className="ft-pin">{flow}</div>
      </FamilyTray>
    );
  }

  const who = whoOf(request);
  return (
    <Dialog.Root open={!!pending} onOpenChange={(open) => !open && finish(null, pendingId)}>
      <Dialog.Portal>
        <Dialog.Backdrop className="party-dialog-scrim" />
        <Dialog.Popup className="party-dialog pin-dialog" data-tv={tv || undefined} data-nav-scope={tv || undefined}>
          {who ? <Avatar id={who.avatar} className="pin-dialog-avatar" /> : <div className="party-dialog-icon" aria-hidden><Lock size={22} /></div>}
          {request && (
            <>
              <Dialog.Title className="party-dialog-title">{request.title}</Dialog.Title>
              {request.text && <Dialog.Description className="party-dialog-text pin-dialog-text">{request.text}</Dialog.Description>}
              {flow}
            </>
          )}
          <Dialog.Close render={<Button size="block" variant="plain" className="pin-cancel" />}>{t("common.cancel")}</Dialog.Close>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
