import { cloneElement, memo, useCallback, useMemo, useState, type HTMLAttributes, type KeyboardEvent, type ReactElement, type ReactNode, type Ref } from "react";
import { cardArtUrl, cardLogoUrl, useArtGate, useNameWait } from "../../lib/ui";
import { Img } from "../Img";
import { TitleLogo } from "../TitleLogo";
import { Skeleton } from "../ui/Skeleton";

export type CardShape = "poster" | "landscape";

type CardProps = Omit<HTMLAttributes<HTMLElement>, "title"> & {
  shape: CardShape;
  /** The picture. When it's missing or doesn't load, `fallback` takes its place. */
  art?: string;
  /** Pictures to try in turn when `art` doesn't load, before `fallback`. */
  artFallbacks?: string[];
  fallback?: ReactNode;
  /** Extra class on the frame (`anime-card-frame`, `card-frame-resume`). */
  frameClass?: string;
  /** Drawn over the art, in order: scrim, title on the art, badges, progress. `.art-after` ones wait for the art (useArtGate). */
  children?: ReactNode;
  /**
   * Buttons on the art (Continue Watching's resume). A button can't sit inside a button, so with actions the card
   * is a focusable `role="link"` that opens on Enter and Space instead.
   */
  actions?: ReactNode;
  title: ReactNode;
  /** The caption's second line (year, facts, download state). */
  detail?: ReactNode;
  /** Digits in the detail at one width (default on). */
  tabular?: boolean;
  /** Keeps the caption when Settings hides card titles and details (it's what you're watching, not a description). */
  keepCaption?: boolean;
  /** After the caption, inside the card (the rating under a poster). */
  trailing?: ReactNode;
  /** The title's tooltip; `title` is the caption. */
  hint?: string;
  /** The card's root element (a button, or the `role="link"` div with `actions`). */
  ref?: Ref<HTMLElement>;
};

/**
 * A title card (docs/ui-components.md U1): art in a 2:3 or 16:9 frame with what goes on it, and the caption
 * under it. Callers add the opening, intent and menu handlers. The `card-*` classes are in styles/cards.css.
 */
export const Card = memo(function Card({
  shape,
  art,
  artFallbacks,
  fallback,
  frameClass,
  children,
  actions,
  title,
  detail,
  tabular = true,
  keepCaption,
  trailing,
  hint,
  className,
  ref,
  ...root
}: CardProps) {
  const sizedArtUrl = cardArtUrl(art, shape);
  const fallbacksKey = artFallbacks?.length ? artFallbacks.join("\n") : "";
  const sizedFallbacks = useMemo(
    () => (fallbacksKey ? artFallbacks!.map((u) => cardArtUrl(u, shape)).filter((u): u is string => !!u) : undefined),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [fallbacksKey, shape],
  );
  const gate = useArtGate(sizedArtUrl, sizedFallbacks);
  const body = (
    <>
      <div className={frameClass ? `card-frame ${frameClass}` : "card-frame"} {...gate}>
        <CardArt src={sizedArtUrl} fallbacks={sizedFallbacks} fallback={fallback} />
        {children}
        {actions}
      </div>
      <div className={keepCaption ? "card-caption card-caption-keep" : "card-caption"}>
        <span className="card-title t-callout">{title}</span>
        {detail != null && <span className={tabular ? "t-caption faint tabular" : "t-caption faint"}>{detail}</span>}
      </div>
      {trailing}
    </>
  );
  const cls = `card card-${shape}${className ? ` ${className}` : ""}`;
  if (!actions)
    return (
      <button ref={ref as Ref<HTMLButtonElement>} className={cls} title={hint} {...root}>
        {body}
      </button>
    );
  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    root.onKeyDown?.(e);
    if (e.target === e.currentTarget && (e.key === "Enter" || e.key === " ")) {
      e.preventDefault();
      e.currentTarget.click();
    }
  };
  return (
    <div ref={ref as Ref<HTMLDivElement>} className={cls} role="link" tabIndex={0} title={hint} {...root} onKeyDown={onKeyDown}>
      {body}
    </div>
  );
});

/**
 * The art to draw: `src` until it fails to load (then undefined, so the caller draws its fallback); a new
 * `src` gets a fresh try. `onError` goes on the image. For cards that draw their own frame (TV's).
 */
export function useCardArt(src?: string) {
  const [failed, setFailed] = useState<string>();
  const shown = src && failed !== src ? src : undefined;
  const onError = useCallback(() => setFailed(shown), [shown]);
  return { shown, onError };
}

/** The art (or the first of `fallbacks` that loads), or `fallback` while there's none or none loaded; a new `src` gets a fresh try. */
export const CardArt = memo(function CardArt({ src, fallbacks, fallback }: { src?: string; fallbacks?: string[]; fallback?: ReactNode }) {
  const { shown, onError } = useCardArt(src);
  return (
    <>
      {shown && <Img src={shown} fallbacks={fallbacks} alt="" fetchPriority="low" className="card-img" onFail={onError} />}
      {!shown && fallback}
    </>
  );
});

/**
 * The scrim and the title on landscape art: the logo when there is one and it loads, else the name. Both wait for the art.
 * `logos` are the title's other logos, `logo` first: the first shaped like a logo that reads is drawn (TitleLogo).
 * While `pending` (the logo isn't known yet) neither shows, for at most `NAME_WAIT` (#343).
 */
export const ArtTitle = memo(function ArtTitle({
  name,
  logo,
  logos,
  pending,
  decorative,
}: {
  name: string;
  logo?: string;
  logos?: string[];
  pending?: boolean;
  /** Hidden from screen readers when `.card-title` already names the card button. */
  decorative?: boolean;
}) {
  return (
    <>
      <div className="card-art-scrim art-after" aria-hidden />
      <LogoOrName
        logo={logo}
        logos={logos}
        pending={pending}
        alt={name}
        decorative={decorative}
        logoClass="card-logo"
        name={
          <span className="card-art-title t-title2 art-after" aria-hidden={decorative || undefined}>
            {name}
          </span>
        }
      />
    </>
  );
});

/**
 * A card's logo, or `name` while there's none or it doesn't load; a new `logo` gets a fresh try. The logo waits for the art (`art-after`).
 * While `pending` (the logo isn't known yet) the name keeps its place unseen, for at most `NAME_WAIT` (#343).
 */
export const LogoOrName = memo(function LogoOrName({
  logo,
  logos,
  pending = false,
  alt,
  decorative,
  logoClass,
  name,
}: {
  logo?: string;
  logos?: string[];
  pending?: boolean;
  alt: string;
  decorative?: boolean;
  logoClass: string;
  name: ReactElement<HTMLAttributes<HTMLElement>>;
}) {
  const isCardLogo = logoClass === "card-logo" || logoClass === "tv-card-logo";
  const sizedLogo = isCardLogo ? cardLogoUrl(logo) : logo;
  const logosKey = logos?.length ? logos.join("\n") : "";
  const sizedLogos = useMemo(
    () => (logosKey ? (isCardLogo ? logos!.map((u) => cardLogoUrl(u) ?? u) : logos) : undefined),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [isCardLogo, logosKey],
  );
  const { shown, onError } = useCardArt(sizedLogo);
  const waiting = useNameWait(pending && !sizedLogo, alt);
  if (shown)
    return (
      <TitleLogo
        src={shown}
        logos={sizedLogos}
        alt={decorative ? "" : alt}
        aria-hidden={decorative || undefined}
        className={`${logoClass} art-after`}
        onFail={onError}
      />
    );
  return waiting ? cloneElement(name, { "data-name-wait": "" } as HTMLAttributes<HTMLElement>) : name;
});

/** A stripe along the bottom of the art for how far in you are (0–1). */
export const ProgressBar = memo(function ProgressBar({ fraction }: { fraction: number }) {
  const clamped = Number.isFinite(fraction) ? Math.min(1, Math.max(0, fraction)) : 0;
  return (
    <div className="progress-track">
      <div className="progress-fill" style={{ transform: `scaleX(${clamped})` }} />
    </div>
  );
});

export function CardSkeleton({ shape = "poster" }: { shape?: CardShape }) {
  return (
    <div className={`card card-${shape}`} aria-hidden>
      <Skeleton className="card-frame" />
      <div className="card-caption">
        <Skeleton shape="line" width="70%" />
      </div>
    </div>
  );
}
