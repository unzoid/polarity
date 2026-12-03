import type { ReactNode } from "react";
import { EmptyArt, type EmptyArtName } from "./EmptyArt";

export type EmptySceneProps = {
  /** The drawing above the words. */
  art: EmptyArtName;
  /** What this place is for, as a heading ("No downloads yet"). */
  title: string;
  /** A line on what fills it, and how. */
  children: ReactNode;
  /** The way to start filling it, as the button under the words. */
  action?: { label: string; onClick: () => void; icon?: ReactNode };
  /** A quieter second way in, under the button. */
  second?: { label: string; onClick: () => void };
  /** `compact`: inside a row of a page (My List's rows), with a smaller drawing. */
  size?: "page" | "compact";
  className?: string;
};

/**
 * A place with nothing in it yet: a drawing of the place, what it's for, and the way to start (docs/ui-components.md
 * U20). For a screen or section that's empty because nothing's been added; a list that couldn't load, or that a
 * filter emptied, keeps the plain `EmptyState` note. Styling in styles/ui/empty-scene.css.
 */
export function EmptyScene({ art, title, children, action, second, size = "page", className }: EmptySceneProps) {
  let cls = size === "compact" ? "empty-scene empty-scene-compact" : "empty-scene";
  if (className) cls += ` ${className}`;
  return (
    <div className={cls}>
      <EmptyArt name={art} />
      <h2 className="empty-scene-title">{title}</h2>
      <p className="empty-scene-body">{children}</p>
      {action && (
        <button type="button" className="empty-scene-btn" onClick={action.onClick}>
          {action.icon}
          {action.label}
        </button>
      )}
      {second && (
        <button type="button" className="empty-scene-link" onClick={second.onClick}>
          {second.label}
        </button>
      )}
    </div>
  );
}
