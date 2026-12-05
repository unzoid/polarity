import "./shortcutsHud.css";
import { Fragment, useEffect, useRef } from "react";
import { isMac, MOD } from "../../lib/platform/device";
import { comboLabel, openSettings, useBindings, type Action } from "../../lib/settings";
import { useLayer } from "../../lib/ui";
import { Close, Controls } from "../icons";

type ShortcutRowSpec =
  | { kind: "action"; label: string; action: Action; hideInPlayer?: boolean }
  | { kind: "pair"; label: string; actions: [Action, Action]; hideInPlayer?: boolean }
  | { kind: "optionalAction"; label: string; actionKey: string; fallbackCombos: readonly string[]; hideInPlayer?: boolean }
  | { kind: "static"; label: string; combos: readonly string[]; joiner?: "/" | "–" | "or" | "space"; hideInPlayer?: boolean };

interface ShortcutGroupSpec {
  id: string;
  title: string;
  rows: readonly ShortcutRowSpec[];
}

const LEFT_GROUPS: readonly ShortcutGroupSpec[] = [
  {
    id: "playback",
    title: "Playback & Seeking",
    rows: [
      { kind: "action", label: "Play / pause", action: "playPause" },
      { kind: "action", label: "Skip back", action: "seekBack" },
      { kind: "action", label: "Skip forward", action: "seekForward" },
      { kind: "pair", label: "Frame step", actions: ["frameBack", "frameForward"] },
      { kind: "static", label: "Jump to 0%–90%", combos: ["0", "9"], joiner: "–" },
      { kind: "static", label: "Speed step / reset", combos: ["[", "]", "Backspace"], joiner: "space" },
      { kind: "static", label: "A–B loop", combos: ["b"] },
      { kind: "action", label: "Skip intro / recap", action: "skip" },
    ],
  },
  {
    id: "audio-subtitles",
    title: "Audio & Subtitles",
    rows: [
      { kind: "action", label: "Mute", action: "mute" },
      { kind: "pair", label: "Volume", actions: ["volumeUp", "volumeDown"] },
      { kind: "action", label: "Subtitles & audio", action: "tracks" },
      { kind: "static", label: "Subtitle sync (±50ms)", combos: ["g", "h"], joiner: "/" },
    ],
  },
];

const RIGHT_GROUPS: readonly ShortcutGroupSpec[] = [
  {
    id: "episodes-nav",
    title: "Episodes & Navigation",
    rows: [
      { kind: "action", label: "Next episode", action: "nextEpisode" },
      { kind: "static", label: "Previous / next episode", combos: ["Shift+P", "Shift+N"], joiner: "/" },
      { kind: "action", label: "Episodes", action: "episodes" },
      { kind: "action", label: "Sources", action: "sources" },
      { kind: "static", label: "Chapters", combos: ["PageUp", "PageDown"], joiner: "/" },
      { kind: "static", label: "Bookmarks", combos: ["Shift+B"] },
    ],
  },
  {
    id: "window-app",
    title: "Window & App",
    rows: [
      { kind: "action", label: "Fullscreen", action: "fullscreen" },
      { kind: "action", label: "Picture in Picture", action: "miniPlayer" },
      { kind: "action", label: "Pin window on top", action: "pinWindow" },
      { kind: "action", label: "Crop mode", action: "fill" },
      { kind: "action", label: "Save a screenshot", action: "screenshot" },
      { kind: "static", label: "Playback info", combos: ["Shift+I"] },
      {
        kind: "optionalAction",
        label: "Command palette",
        actionKey: "commandPalette",
        fallbackCombos: [`${MOD}+p`, isMac ? "Shift+Meta+k" : "Ctrl+Shift+k"],
        hideInPlayer: true,
      },
      { kind: "action", label: "Search", action: "search" },
    ],
  },
];

const KEY_ALIASES: Record<string, string> = {
  Backspace: "⌫",
  PageUp: "PgUp",
  PageDown: "PgDn",
};

function displayComboKeys(combo: string): string[] {
  return comboLabel(combo).map((k) => KEY_ALIASES[k] ?? k);
}

function ComboCaps({ combo }: { combo: string }) {
  const keys = displayComboKeys(combo);
  return (
    <span className="shud-combo">
      {keys.map((k, i) => (
        <kbd key={`${k}-${i}`} className="shud-key">
          {k}
        </kbd>
      ))}
    </span>
  );
}

function ComboList({ combos, joiner = "or" }: { combos: readonly string[]; joiner?: "/" | "–" | "or" | "space" }) {
  if (!combos.length) return <span className="shud-unbound">Not set</span>;
  return (
    <span className="shud-keys">
      {combos.map((combo, i) => (
        <Fragment key={`${combo}-${i}`}>
          {i > 0 && joiner !== "space" && <span className="shud-sep">{joiner}</span>}
          <ComboCaps combo={combo} />
        </Fragment>
      ))}
    </span>
  );
}

export interface ShortcutsHudProps {
  open: boolean;
  onClose: () => void;
  /** Optional custom handler for "Customize Shortcuts" (defaults to `openSettings("controls")`). */
  onCustomize?: () => void;
  /** `"auto"` adapts to app light/dark theme or parent `.player`; `"dark"` forces dark player scheme. */
  surface?: "auto" | "dark";
  /** When true (opened inside the Player), hides app-only shortcuts that are inactive during playback. */
  inPlayer?: boolean;
}

/**
 * Instant (`0ms` open/close) Keyboard Shortcuts Cheat Sheet Overlay (`?`).
 * Reads live remapped bindings via `useBindings()` so keycaps always reflect the user's actual bindings.
 */
export function ShortcutsHud({ open, onClose, onCustomize, surface = "auto", inPlayer = false }: ShortcutsHudProps) {
  const dialogRef = useRef<HTMLDivElement>(null);
  const bindings = useBindings();
  const bindingsMap = bindings as Record<string, readonly string[] | undefined>;
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useLayer(dialogRef, open, onClose, { modal: true });

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.repeat || e.isComposing) return;
      if (e.ctrlKey || e.altKey || e.metaKey) return;
      if (e.key === "?") {
        e.preventDefault();
        e.stopPropagation();
        closeRef.current();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [open]);

  if (!open) return null;

  const handleCustomize = () => {
    onClose();
    if (onCustomize) onCustomize();
    else openSettings("controls");
  };

  const renderRowKeys = (row: ShortcutRowSpec) => {
    switch (row.kind) {
      case "action":
        return <ComboList combos={bindings[row.action]} joiner="or" />;
      case "pair": {
        const [a, b] = row.actions;
        const first = bindings[a][0];
        const second = bindings[b][0];
        const pair = [first, second].filter((c): c is string => !!c);
        return <ComboList combos={pair} joiner="/" />;
      }
      case "optionalAction": {
        const live = bindingsMap[row.actionKey];
        return <ComboList combos={live ?? row.fallbackCombos} joiner="or" />;
      }
      case "static":
        return <ComboList combos={row.combos} joiner={row.joiner ?? "or"} />;
    }
  };

  const renderGroup = (group: ShortcutGroupSpec) => {
    const rows = inPlayer ? group.rows.filter((row) => !row.hideInPlayer) : group.rows;
    return (
      <section key={group.id} className="shud-group" aria-labelledby={`shud-group-${group.id}`}>
        <h3 id={`shud-group-${group.id}`} className="shud-group-title">
          {group.title}
        </h3>
        <ul className="shud-list">
          {rows.map((row) => (
            <li key={row.label} className="shud-row">
              <span className="shud-action">{row.label}</span>
              {renderRowKeys(row)}
            </li>
          ))}
        </ul>
      </section>
    );
  };

  return (
    <div
      className={surface === "dark" ? "shud-layer scheme-dark" : "shud-layer"}
      data-surface={surface}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={dialogRef}
        className="shud-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="shud-title"
        tabIndex={-1}
      >
        <header className="shud-head">
          <h2 id="shud-title" className="shud-title">
            Keyboard Shortcuts
          </h2>
          <button type="button" className="shud-close" aria-label="Close shortcuts" onClick={onClose}>
            <Close size={16} />
          </button>
        </header>

        <div className="shud-body">
          <div className="shud-columns">
            <div className="shud-col">{LEFT_GROUPS.map(renderGroup)}</div>
            <div className="shud-col">{RIGHT_GROUPS.map(renderGroup)}</div>
          </div>
        </div>

        <footer className="shud-foot">
          <span className="shud-hint">
            Press <kbd className="shud-key shud-key-sm">?</kbd> or <kbd className="shud-key shud-key-sm">Esc</kbd> to close
          </span>
          <button type="button" className="shud-customize" onClick={handleCustomize}>
            <Controls size={14} />
            Customize Shortcuts
          </button>
        </footer>
      </div>
    </div>
  );
}
