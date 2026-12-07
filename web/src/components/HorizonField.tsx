export type HorizonVariant = "hero" | "stage" | "cta" | "header" | "quiet";
export type HorizonPoles = "spectrum" | "violet" | "cool" | "warm";

export type HorizonFieldProps = {
  variant: HorizonVariant;
  poles?: HorizonPoles;
  /** Retained for layout call-site parity; contrast veils are handled in CSS per variant. */
  calm?: () => readonly (Element | null | undefined)[];
  class?: string;
};

const FIELD_PHOTOS: Record<HorizonPoles, string> = {
  spectrum: "/fields/bg-spectrum.webp",
  violet: "/fields/bg-violet.webp",
  cool: "/fields/bg-cool.webp",
  warm: "/fields/bg-warm.webp",
};

const DEFAULT_POLES: Record<HorizonVariant, HorizonPoles> = {
  hero: "spectrum",
  stage: "spectrum",
  cta: "violet",
  header: "spectrum",
  quiet: "violet",
};

/**
 * HorizonField — Conduit-inspired heavily blurred photographic backdrops in Polarity's delta palette.
 *
 * Pure DOM/CSS (zero WebGL runtime overhead): each surface renders an out-of-focus atmospheric photograph
 * paired with theme-aware grading and contrast veils defined in `src/styles.css`.
 */
export function HorizonField(props: HorizonFieldProps) {
  const poles = (): HorizonPoles => props.poles ?? DEFAULT_POLES[props.variant];
  const eager = () => props.variant === "hero" || props.variant === "header";

  return (
    <div
      aria-hidden="true"
      data-hz-variant={props.variant}
      data-hz-poles={poles()}
      class={`hz-photo isolate pointer-events-none overflow-hidden select-none ${props.class ?? "relative"}`}
    >
      <img
        src={FIELD_PHOTOS[poles()]}
        alt=""
        aria-hidden="true"
        width="1600"
        height="900"
        decoding="async"
        loading={eager() ? "eager" : "lazy"}
        fetchpriority={props.variant === "hero" ? "high" : undefined}
        class="hz-photo-img"
      />
    </div>
  );
}
