const NAME = "skel-pulse";
/** One full breath: 0.90s up, 0.90s down (`alternate`), as PolarSkeleton on iOS. */
const PERIOD = 1800;
/** Reading-order stagger across the viewport, about 35ms a poster as on iOS. */
const SPREAD_X = 320;
const SPREAD_Y = 160;

type Pending = { el: HTMLElement; anim: Animation };

/**
 * Phase-locks every skeleton pulse (styles/ui/skeleton.css) to the document clock, so blocks that mount at
 * different moments still breathe together, then staggers them by where they sit on screen so the pulse reads
 * left to right, top to bottom. Works by setting `--skel-d` (a negative `animation-delay`) on the block, which
 * shifts the running animation's phase without restarting it or overriding `animation-play-state`.
 */
export function installSkeletonSync() {
  if (typeof document === "undefined" || typeof document.timeline === "undefined") return;
  let queue: Pending[] = [];
  let frame = 0;

  const flush = () => {
    frame = 0;
    const batch = queue;
    queue = [];
    const now = Number(document.timeline.currentTime ?? 0);
    const w = window.innerWidth || 1, h = window.innerHeight || 1;
    const rtl = document.documentElement.dir === "rtl";
    // Read every rect first, then write, so a screenful of skeletons costs one layout.
    const offsets = batch.map(({ el }) => {
      const r = el.getBoundingClientRect();
      const x = Math.min(1, Math.max(0, (rtl ? w - r.right : r.left) / w));
      const y = Math.min(1, Math.max(0, r.top / h));
      return x * SPREAD_X + y * SPREAD_Y;
    });
    batch.forEach(({ el, anim }, i) => {
      const current = anim.currentTime;
      if (current == null) return;
      // Local time = currentTime - delay; we want it ≡ now - stagger (mod PERIOD), with delay in (-PERIOD, 0].
      const want = Number(current) - (now - offsets[i]!);
      const delay = (((want % PERIOD) + PERIOD) % PERIOD) - PERIOD;
      el.style.setProperty("--skel-d", `${Math.round(delay)}ms`);
    });
  };

  document.addEventListener(
    "animationstart",
    (e) => {
      if (e.animationName !== NAME || !(e.target instanceof HTMLElement)) return;
      const el = e.target;
      const pseudo = e.pseudoElement || null;
      const anim = el.getAnimations({ subtree: !!pseudo }).find((a) => {
        const fx = a.effect as KeyframeEffect | null;
        return (a as CSSAnimation).animationName === NAME && fx?.target === el && (fx.pseudoElement ?? null) === pseudo;
      });
      if (!anim) return;
      queue.push({ el, anim });
      if (!frame) frame = requestAnimationFrame(flush);
    },
    true,
  );
}
