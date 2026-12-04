import { useRef, type CSSProperties, type ReactNode } from "react";
import { useBackdropTrailer, usePageOnTop, type BackdropTrailerHandle } from "../../BackdropTrailer";
import { DetailArt, DetailFade } from "../../DetailArt";
import { EdgeBlur } from "../../EdgeBlur";
import { Reset, Volume, VolumeMuted } from "../../icons";
import { Img } from "../../Img";
import { SwapIcon } from "../../SwapIcon";
import { useTrailerOpen } from "../../Trailer";
import { DetailSkeleton } from "../../title/DetailSkeleton";
import { DetailPending } from "../../title/HeroSkeleton";
import { useDarkHero, useShowDarkHero } from "../../title/darkHero";
import { IconButton } from "../../ui/Button";
import { usePrefs } from "../../../lib/settings";
import { useFoldSnap, useFormFactor, usePageTogether } from "../../../lib/ui";
import { useSheetCount } from "./titleModel";

/** Shared refs, form-factor, sheet counter, backdrop trailer, and page-together state for classic detail screens. */
export function useClassicDetail(trailerId: string | undefined, active: boolean, ready: boolean) {
  const phone = useFormFactor().form === "phone";
  const root = useRef<HTMLDivElement>(null), scroller = useRef<HTMLDivElement>(null), top = useRef<HTMLDivElement>(null);
  const onTop = usePageOnTop(root);
  const [sheets, onSheet] = useSheetCount();
  const bigTrailer = !!useTrailerOpen();
  const trailer = useBackdropTrailer(trailerId, { active: onTop && active, paused: sheets > 0 || bigTrailer, scroller });
  const together = usePageTogether(ready);
  return { phone, root, scroller, top, onTop, onSheet, trailer, together };
}

export type ClassicDetailState = ReturnType<typeof useClassicDetail>;

/** Shared backdrop/scroll/fold shell for classic `Detail.tsx` and `AnimeDetail.tsx`. */
export function ClassicDetailShell({
  shell, className, dataAttrs, extraStyle, background, blurFallbacks, hero, children,
}: {
  shell: ClassicDetailState; className: string; dataAttrs?: Record<string, string | number | boolean | undefined>;
  extraStyle?: CSSProperties; background?: string; blurFallbacks: (string | undefined)[]; hero: ReactNode; children: ReactNode;
}) {
  const { phone, root, scroller, top, onTop, trailer, together } = shell;
  const { pageBackdrop, pageBackdropIntensity } = usePrefs();
  const bgIntensity = Math.min(1, Math.max(0.1, pageBackdropIntensity / 100));
  const pinnedBackdrop = !phone && pageBackdrop;
  const darkHero = useDarkHero();
  useFoldSnap(scroller, pageBackdrop);
  useShowDarkHero(darkHero && onTop, top);
  const fallbacks = blurFallbacks.filter((u): u is string => !!u);

  const art = (
    <DetailArt src={background}>
      <Img src={background} alt="" loading="eager" fetchPriority="high" className="detail-bg-sharp" />
      {trailer.node}
      <Img src={background} fallbacks={fallbacks} alt="" loading="eager" className="detail-bg-blur" />
      {!pinnedBackdrop && <DetailFade />}
      <div className="detail-bg-scrim" />
    </DetailArt>
  );

  return (
    <div
      className={className}
      ref={(node) => { root.current = node; together.ref(node); }}
      data-trailer={trailer.visible}
      data-page-backdrop={pageBackdrop ? "on" : "off"}
      data-ready={phone ? together.state : undefined}
      style={{ ...extraStyle, "--detail-bg-intensity": String(bgIntensity) } as CSSProperties}
      {...dataAttrs}
    >
      {phone && <DetailSkeleton />}
      {phone && pageBackdrop && <div className="detail-bg-ambient" aria-hidden><Img src={background} fallbacks={fallbacks} alt="" loading="eager" className="detail-bg-blur" /></div>}
      {pinnedBackdrop && art}
      <div className="scroll detail-scroll" ref={scroller}>
        {darkHero ? <div className="detail-top scheme-dark" ref={top}>{art}{hero}</div> : <>{!pinnedBackdrop && art}{hero}</>}
        {children}
      </div>
      {pinnedBackdrop && <EdgeBlur className="detail-fold" />}
    </div>
  );
}

/** Shared loading state for classic detail screens. */
export function ClassicDetailLoading({ shell, className }: { shell: ClassicDetailState; className: string }) {
  return shell.phone ? <div className={className} ref={shell.together.ref} data-ready={shell.together.state}><DetailSkeleton /></div> : <DetailPending />;
}

/** Shared trailer mute/replay glass button for `DetailHero` and `AnimeHero`. */
export function TrailerMuteButton({ trailer }: { trailer?: BackdropTrailerHandle }) {
  if (!trailer || trailer.state === "idle") return null;
  const ended = trailer.state === "ended";
  return (
    <IconButton
      variant="glass" className="detail-mute" onClick={ended ? trailer.replay : trailer.toggleMute}
      label={ended ? "Replay trailer" : trailer.muted ? "Turn trailer sound on" : "Mute trailer"}
      title={ended ? "Replay trailer" : trailer.muted ? "Sound on" : "Mute"}
    >
      <SwapIcon state={ended ? "ended" : trailer.muted ? "muted" : "sound"}>
        {ended ? <Reset size={20} /> : trailer.muted ? <VolumeMuted size={20} /> : <Volume size={20} />}
      </SwapIcon>
    </IconButton>
  );
}
