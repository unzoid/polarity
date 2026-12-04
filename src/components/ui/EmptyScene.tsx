import type { ReactNode } from "react";
import { EmptyArt, type EmptyArtName } from "./EmptyArt";

export type EmptySceneProps = {
  art: EmptyArtName;
  title: string;
  children: ReactNode;
  action?: { label: string; onClick: () => void; icon?: ReactNode };
  second?: { label: string; onClick: () => void };
  size?: "page" | "compact";
  className?: string;
};

export function EmptyScene({ art, title, children, action, second, size = "page", className }: EmptySceneProps) {
  return (
    <div className={["empty-scene", size === "compact" && "empty-scene-compact", className].filter(Boolean).join(" ")}>
      <EmptyArt name={art} />
      <h2 className="empty-scene-title">{title}</h2>
      <p className="empty-scene-body">{children}</p>
      {action && (
        <button type="button" className="empty-scene-btn" onClick={action.onClick}>
          {action.icon}
          {action.label}
        </button>
      )}
      {second && <button type="button" className="empty-scene-link" onClick={second.onClick}>{second.label}</button>}
    </div>
  );
}
