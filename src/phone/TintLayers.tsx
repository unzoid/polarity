import { useState, type CSSProperties } from "react";
import type { Tint } from "./tint";

type Layer = { key: number; id: string; style?: CSSProperties };

const idOf = (t: Tint | undefined) => (t ? `${t.dark}|${t.light}` : "");
const styleOf = (t: Tint | undefined) => (t ? ({ "--tint-dark": t.dark, "--tint-light": t.light } as CSSProperties) : undefined);

/**
 * The page's tint (`.ph-tint`, phone.css), one layer per colour: a new colour fades in over the last by its
 * `opacity` alone, which the compositor runs without repainting anything. (Transitioning the gradient's colour
 * instead repainted a screen-tall gradient, and the scroller's content around it, every frame for 0.9 s each time
 * the featured card turned.) At most three are drawn: the settled one and two still fading in, when the card is
 * swiped quickly; each one that finishes takes the ones under it away.
 */
export function TintLayers({ tint }: { tint: Tint | undefined }) {
  const id = idOf(tint);
  const [layers, setLayers] = useState<Layer[]>(() => [{ key: 0, id, style: styleOf(tint) }]);
  const last = layers[layers.length - 1];
  if (last.id !== id) setLayers([...layers.slice(-2), { key: last.key + 1, id, style: styleOf(tint) }]);
  return layers.map((l, i) => (
    <div
      key={l.key}
      className="ph-tint"
      style={l.style}
      data-entering={i > 0 || undefined}
      aria-hidden
      onAnimationEnd={i > 0 ? () => setLayers((all) => all.slice(Math.max(0, all.findIndex((x) => x.key === l.key)))) : undefined}
    />
  ));
}
