import { memo, useCallback, useEffect, useState, type CSSProperties } from "react";
import { prefersReducedMotion } from "../lib/ui";
import { useArtTint, useTintSource, type Tint, type TintSource } from "./tint";

type Layer = { key: number; id: string; style?: CSSProperties };

const idOf = (t: Tint | undefined) => (t ? `${t.dark}|${t.light}` : "");
const styleOf = (t: Tint | undefined) => (t ? ({ "--tint-dark": t.dark, "--tint-light": t.light } as CSSProperties) : undefined);

/** Fallback cleanup after the 900 ms fade in case `animationend` is skipped (tab switch / `content-visibility: hidden`). */
const FADE_CLEANUP_MS = 960;

/**
 * The page's tint (`.ph-tint`, phone.css), one layer per colour: a new colour fades in over the last by its
 * `opacity` alone, which the compositor runs without repainting anything. Capped at two layers (settled base +
 * entering overlay) with a fallback timeout so layers never leak when a tab hides mid-fade or motion is reduced.
 */
export const TintLayers = memo(function TintLayers({ tint: directTint, source }: { tint?: Tint; source?: TintSource }) {
  const src = useTintSource(source);
  const sourcedTint = useArtTint(src);
  const tint = source ? sourcedTint : directTint;
  const id = idOf(tint);
  const [layers, setLayers] = useState<Layer[]>(() => [{ key: 0, id, style: styleOf(tint) }]);

  useEffect(() => {
    setLayers((all) => {
      const last = all[all.length - 1];
      if (last.id === id) return all;
      const next: Layer = { key: last.key + 1, id, style: styleOf(tint) };
      if (prefersReducedMotion()) return [next];
      // Keep the settled base layer (all[0]) and replace any mid-fade overlay so at most 2 layers exist.
      return [all[0], next];
    });
  }, [id, tint]);

  const settle = useCallback((key: number) => {
    setLayers((all) => {
      if (all.length <= 1) return all;
      const idx = all.findIndex((x) => x.key === key);
      if (idx <= 0) return all;
      return all.slice(idx);
    });
  }, []);

  const topKey = layers.length > 1 ? layers[layers.length - 1].key : -1;
  useEffect(() => {
    if (topKey < 0) return;
    const t = window.setTimeout(() => settle(topKey), FADE_CLEANUP_MS);
    return () => window.clearTimeout(t);
  }, [topKey, settle]);

  return layers.map((l, i) => (
    <div
      key={l.key}
      className="ph-tint"
      style={l.style}
      data-entering={i > 0 || undefined}
      aria-hidden
      onAnimationEnd={i > 0 ? () => settle(l.key) : undefined}
    />
  ));
});
