import "./shortcutsHud.css";
import { Fragment, useEffect, useRef } from "react";
import { t, useT } from "../../lib/i18n";
import { isMac, MOD } from "../../lib/platform/device";
import { comboLabel, openSettings, useBindings, type Action } from "../../lib/settings";
import { useLayer } from "../../lib/ui";
import { Close, Controls } from "../icons";

type ShortcutRowSpec =
  | { kind: "action"; id: string; label: () => string; action: Action; hideInPlayer?: boolean }
  | { kind: "pair"; id: string; label: () => string; actions: [Action, Action]; hideInPlayer?: boolean }
  | { kind: "optionalAction"; id: string; label: () => string; actionKey: string; fallbackCombos: readonly string[]; hideInPlayer?: boolean }
  | { kind: "static"; id: string; label: () => string; combos: readonly string[]; joiner?: "/" | "–" | "or" | "space"; hideInPlayer?: boolean };

interface ShortcutGroupSpec {
  id: string;
  title: () => string;
  rows: readonly ShortcutRowSpec[];
}

const LEFT_GROUPS: readonly ShortcutGroupSpec[] = [
  {
    id: "playback",
    title: () => t("player.shortcuts.groupPlayback"),
    rows: [
      { kind: "action", id: "playPause", label: () => t("player.shortcuts.playPause"), action: "playPause" },
      { kind: "action", id: "seekBack", label: () => t("player.shortcuts.skipBack"), action: "seekBack" },
      { kind: "action", id: "seekForward", label: () => t("player.shortcuts.skipForward"), action: "seekForward" },
      { kind: "pair", id: "frameStep", label: () => t("player.shortcuts.frameStep"), actions: ["frameBack", "frameForward"] },
      { kind: "static", id: "jumpPct", label: () => t("player.shortcuts.jumpPercent"), combos: ["0", "9"], joiner: "–" },
      { kind: "static", id: "speedStep", label: () => t("player.shortcuts.speedStepReset"), combos: ["[", "]", "Backspace"], joiner: "space" },
      { kind: "static", id: "abLoop", label: () => t("player.shortcuts.abLoop"), combos: ["b"] },
      { kind: "action", id: "skip", label: () => t("player.shortcuts.skipIntroRecap"), action: "skip" },
    ],
  },
  {
    id: "audio-subtitles",
    title: () => t("profile.audioSubtitlesTitle"),
    rows: [
      { kind: "action", id: "mute", label: () => t("player.mute"), action: "mute" },
      { kind: "pair", id: "volume", label: () => t("player.shortcuts.volume"), actions: ["volumeUp", "volumeDown"] },
      { kind: "action", id: "tracks", label: () => t("player.shortcuts.subtitlesAndAudio"), action: "tracks" },
      { kind: "static", id: "subSync", label: () => t("player.shortcuts.subtitleSync"), combos: ["g", "h"], joiner: "/" },
    ],
  },
];

const RIGHT_GROUPS: readonly ShortcutGroupSpec[] = [
  {
    id: "episodes-nav",
    title: () => t("player.shortcuts.groupEpisodesNav"),
    rows: [
      { kind: "action", id: "nextEpisode", label: () => t("player.shortcuts.nextEpisode"), action: "nextEpisode" },
      { kind: "static", id: "prevNextEp", label: () => t("player.shortcuts.prevNextEpisode"), combos: ["Shift+P", "Shift+N"], joiner: "/" },
      { kind: "action", id: "episodes", label: () => t("player.episodes.title"), action: "episodes" },
      { kind: "action", id: "sources", label: () => t("player.sources"), action: "sources" },
      { kind: "static", id: "chapters", label: () => t("player.chapters.title"), combos: ["PageUp", "PageDown"], joiner: "/" },
      { kind: "static", id: "bookmarks", label: () => t("player.bookmarks.shortTitle"), combos: ["Shift+B"] },
    ],
  },
  {
    id: "window-app",
    title: () => t("player.shortcuts.groupWindowApp"),
    rows: [
      { kind: "action", id: "fullscreen", label: () => t("player.fullscreen"), action: "fullscreen" },
      { kind: "action", id: "miniPlayer", label: () => t("player.shortcuts.pictureInPicture"), action: "miniPlayer" },
      { kind: "action", id: "pinWindow", label: () => t("player.shortcuts.pinWindow"), action: "pinWindow" },
      { kind: "action", id: "fill", label: () => t("player.shortcuts.cropMode"), action: "fill" },
      { kind: "action", id: "screenshot", label: () => t("player.shortcuts.saveScreenshot"), action: "screenshot" },
      { kind: "static", id: "stats", label: () => t("player.stats.title"), combos: ["Shift+I"] },
      {
        kind: "optionalAction",
        id: "commandPalette",
        label: () => t("player.shortcuts.commandPalette"),
        actionKey: "commandPalette",
        fallbackCombos: [`${MOD}+p`, isMac ? "Shift+Meta+k" : "Ctrl+Shift+k"],
        hideInPlayer: true,
      },
      { kind: "action", id: "search", label: () => t("common.search"), action: "search" },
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
  const tr = useT();
  if (!combos.length) return <span className="shud-unbound">{tr("player.shortcuts.notSet")}</span>;
  const sep = joiner === "or" ? tr("common.or") : joiner;
  return (
    <span className="shud-keys">
      {combos.map((combo, i) => (
        <Fragment key={`${combo}-${i}`}>
          {i > 0 && joiner !== "space" && <span className="shud-sep">{sep}</span>}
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
  const tr = useT();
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
          {group.title()}
        </h3>
        <ul className="shud-list">
          {rows.map((row) => (
            <li key={row.id} className="shud-row">
              <span className="shud-action">{row.label()}</span>
              {renderRowKeys(row)}
            </li>
          ))}
        </ul>
      </section>
    );
  };

  const hintParts = tr("player.shortcuts.closeHint", { esc: "\u0001", help: "\u0000" }).split(/(\u0000|\u0001)/);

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
            {tr("player.shortcuts.title")}
          </h2>
          <button type="button" className="shud-close" aria-label={tr("player.shortcuts.closeAria")} onClick={onClose}>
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
            {hintParts.map((part, idx) =>
              part === "\u0000" ? <kbd key={idx} className="shud-key shud-key-sm">?</kbd>
              : part === "\u0001" ? <kbd key={idx} className="shud-key shud-key-sm">Esc</kbd>
              : <Fragment key={idx}>{part}</Fragment>,
            )}
          </span>
          <button type="button" className="shud-customize" onClick={handleCustomize}>
            <Controls size={14} />
            {tr("player.shortcuts.customize")}
          </button>
        </footer>
      </div>
    </div>
  );
}
