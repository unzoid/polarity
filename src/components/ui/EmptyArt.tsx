import type { CSSProperties } from "react";
import { EMPTY_ART } from "./emptyArt.generated";

export type EmptyArtName = keyof typeof EMPTY_ART;

/**
 * One of the empty states' isometric line drawings (drawn by scripts/emptyArt.ts), coloured for the scheme by
 * empty-scene.css, at one scale for all of them (`--ea-scale`) so their objects keep their sizes to each other.
 * Decorative: the words next to it say what it means.
 */
export function EmptyArt({ name, className }: { name: EmptyArtName; className?: string }) {
  const art = EMPTY_ART[name];
  return (
    <svg
      className={className ? `empty-art ${className}` : "empty-art"}
      viewBox={`0 0 ${art.w} ${art.h}`}
      width={art.w}
      height={art.h}
      fill="none"
      style={{ "--ea-w": art.w } as CSSProperties}
      aria-hidden
      focusable="false"
    >
      {art.paths.map(([cls, d], i) => (
        <path key={i} className={`ea-${cls}`} d={d} />
      ))}
    </svg>
  );
}
