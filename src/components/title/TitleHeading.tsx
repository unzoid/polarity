import { useEffect, useRef, useState } from "react";
import { LOGO_SPOTS, useNameWait } from "../../lib/ui";
import { TitleLogo, logoReady } from "../TitleLogo";
import { useDarkHero } from "./darkHero";

export type HeadingLook = "hero" | "detail" | "tv-stage" | "tv-detail" | "tv-panel";

function useLogoSpot(look: HeadingLook) {
  const dark = useDarkHero();
  return look === "detail" && dark ? LOGO_SPOTS["detail-dark"] : LOGO_SPOTS[look];
}

/** A title's logo or name heading (waiting up to NAME_WAIT while logo is pending so nothing jumps). */
export function TitleHeading({
  name, logo, logos, backdrop, look, pending = false, onLogoFail, onSettled,
}: {
  name: string; logo?: string; logos?: string[]; backdrop?: string; look: HeadingLook;
  pending?: boolean; onLogoFail?: () => void; onSettled?: () => void;
}) {
  const panel = look === "tv-panel", Heading = panel ? "h2" : "h1";
  const [failed, setFailed] = useState<string>();
  const waiting = useNameWait(pending && !logo, name);
  const settled = useRef(onSettled);
  settled.current = onSettled;
  const nameShown = !(logo && failed !== logo) && !waiting;
  const spot = useLogoSpot(look);
  useEffect(() => { if (nameShown) settled.current?.(); }, [nameShown, name]);

  if (logo && failed !== logo) {
    return (
      <Heading className="title-heading" aria-label={name}>
        <TitleLogo src={logo} logos={logos} backdrop={backdrop} spot={spot} alt="" className={`${look}-logo art-after`} loading={panel ? undefined : "eager"} onReady={() => settled.current?.()} onFail={() => { setFailed(logo); onLogoFail?.(); }} />
      </Heading>
    );
  }
  const cls = `${panel || look.startsWith("tv-") ? "" : "t-display "}${look}-title art-after${logo && failed === logo ? " name-in" : ""}`;
  return <Heading className={cls} title={panel ? undefined : name} data-name-wait={waiting ? "" : undefined}>{name}</Heading>;
}

/** Whether a page's TitleHeading is done (for useReadyTogether). */
export function useHeadingReady({ logo, logos, backdrop, look, pending = false }: { logo?: string; logos?: string[]; backdrop?: string; look: HeadingLook; pending?: boolean }) {
  const key = `${logo ?? ""}|${pending}`, [settledFor, setSettledFor] = useState<string>(), spot = useLogoSpot(look);
  const now = !pending && (!logo || logoReady(logo, logos, backdrop, spot));
  return { ready: now || settledFor === key, onSettled: () => setSettledFor(key) };
}
