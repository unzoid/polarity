import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowUp, Backspace } from "../components/icons";
import { TV_OSK_EVENT, useGamepadConnected, type TvOskKey } from "./gamepad";
import { playSound } from "./sounds";
import { PadGlyph } from "./TvChrome";

const ABC_KEYS = [..."abcdefghijklmnopqrstuvwxyz1234567890'-"];
const QWERTY_KEYS = [..."1234567890qwertyuiopasdfghjkl'zxcvbnm-"];
const URL_EXTRA = [":", "/", "."];
const LAYOUT_STORAGE = "polar.tvKeyboardLayout";
const KEY_RE = /^[\p{L}\p{N} '&:-]$/u;
const URL_KEY_RE = /^[\p{L}\p{N} '&:./?=_~%+,-]$/u;

function readLayout(): "qwerty" | "abc" {
  try {
    return localStorage.getItem(LAYOUT_STORAGE) === "abc" ? "abc" : "qwerty";
  } catch {
    return "qwerty";
  }
}

/**
 * The on-screen keyboard: a text line with a caret, Space / Delete / Clear / Layout (QWERTY or ABC),
 * then letters and digits. A real keyboard types straight in too.
 *
 * `caps` is for names rather than searches: each word starts with a capital
 * (like a phone keyboard), Shift flips the case of the next letter, and a
 * real keyboard's case is kept. Without it everything is lowercase.
 */
export function TvKeyboard({
  text,
  onChange,
  onSubmit,
  placeholder,
  active,
  max = 60,
  caps = false,
  url = false,
}: {
  text: string;
  onChange: (text: string) => void;
  /** Enter pressed in the text field (rather than on an on-screen key). */
  onSubmit?: () => void;
  placeholder: string;
  /** Whether a real keyboard should type here (the screen is on top). */
  active: boolean;
  max?: number;
  caps?: boolean;
  /** Allow URL characters (:, /, ., ?, &, =, _) for entering add-on manifest URLs on TV. */
  url?: boolean;
}) {
  const field = useRef<HTMLDivElement>(null);
  const keys = useRef<HTMLDivElement>(null);
  const submitRef = useRef(onSubmit);
  submitRef.current = onSubmit;
  const [shift, setShift] = useState(false);
  const [layout, setLayout] = useState<"qwerty" | "abc">(readLayout);
  const toggleLayout = useCallback(() => {
    setLayout((prev) => {
      const next = prev === "qwerty" ? "abc" : "qwerty";
      try {
        localStorage.setItem(LAYOUT_STORAGE, next);
      } catch {}
      return next;
    });
  }, []);
  const toggleShift = useCallback(() => setShift((s) => !s), []);
  const autoCap = caps && (text === "" || text.endsWith(" "));
  const upper = caps && autoCap !== shift;

  const textRef = useRef(text);
  textRef.current = text;
  const changeRef = useRef(onChange);
  changeRef.current = onChange;
  const maxRef = useRef(max);
  maxRef.current = max;
  const set = useCallback((t: string) => changeRef.current(t.slice(0, maxRef.current)), []);
  const type = useCallback(
    (s: string) => {
      changeRef.current((textRef.current + s).slice(0, maxRef.current));
      setShift(false);
    },
    [],
  );
  const erase = useCallback(() => changeRef.current(textRef.current.slice(0, -1)), []);
  const clear = useCallback(() => changeRef.current(""), []);
  const connected = useGamepadConnected();

  // Keep the end of long queries and the caret in view once past ~16 characters (avoid sync scrollWidth on short text).
  useEffect(() => {
    if (text.length < 16) return;
    const raf = requestAnimationFrame(() => {
      const el = field.current;
      if (el) el.scrollLeft = el.scrollWidth;
    });
    return () => cancelAnimationFrame(raf);
  }, [text]);

  // Controller shortcuts while focused in the keyboard pane: Y inserts Space, X deletes.
  useEffect(() => {
    if (!active) return;
    const onOsk = (e: Event) => {
      const button = (e as CustomEvent<TvOskKey>).detail;
      if (button === "y") {
        if (textRef.current.length >= max) return playSound("edge");
        type(" ");
        playSound("select");
      } else if (button === "x") {
        if (!textRef.current) return playSound("edge");
        erase();
        playSound("back");
      }
    };
    window.addEventListener(TV_OSK_EVENT, onOsk);
    return () => window.removeEventListener(TV_OSK_EVENT, onOsk);
  }, [active, max, type, erase]);

  // A physical keyboard types without visiting the on-screen keys. Capture
  // phase, so Backspace deletes a letter before it can mean "Back" (once the
  // field is empty, it's Back again).
  //
  // Typing on it moves focus off the on-screen key you were on and into the
  // field, so Enter afterwards searches instead of pressing that key.
  useEffect(() => {
    if (!active) return;
    const toField = () => {
      if (keys.current?.contains(document.activeElement)) field.current?.focus({ preventScroll: true });
    };
    const allowed = url ? URL_KEY_RE : KEY_RE;
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.key.length === 1 && allowed.test(e.key)) {
        e.preventDefault();
        type(caps || url ? e.key : e.key.toLowerCase());
        toField();
      } else if (e.key === "Backspace" && textRef.current) {
        e.preventDefault();
        erase();
        toField();
      } else if (e.key === "Enter" && document.activeElement === field.current && submitRef.current) {
        e.preventDefault();
        submitRef.current();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [active, caps, url, type, erase, set]);

  return (
    <>
      {/* Clickable (focus leaves the on-screen keys), but not a stop for the arrows: tabIndex -1. */}
      <div ref={field} className="tv-search-field" tabIndex={-1} role="textbox" aria-label={placeholder} aria-live="polite" data-nav-keep>
        {/* Empty: the caret waits at the start, where typing begins, before the placeholder. */}
        {text ? <span>{text}</span> : <span className="tv-caret" aria-hidden />}
        {text ? <span className="tv-caret" aria-hidden /> : <span className="tv-search-placeholder">{placeholder}</span>}
      </div>
      <div ref={keys} className="tv-osk-keyboard">
        <TvKeyboardGrid
          layout={layout}
          upper={upper}
          caps={caps}
          url={url}
          connected={connected}
          onType={type}
          onErase={erase}
          onClear={clear}
          onToggleShift={toggleShift}
          onToggleLayout={toggleLayout}
        />
      </div>
    </>
  );
}

/** Memoized key grid: typing characters never re-renders all 38–41 key buttons unless layout/case/pad changes. */
const TvKeyboardGrid = memo(function TvKeyboardGrid({
  layout,
  upper,
  caps,
  url,
  connected,
  onType,
  onErase,
  onClear,
  onToggleShift,
  onToggleLayout,
}: {
  layout: "qwerty" | "abc";
  upper: boolean;
  caps: boolean;
  url: boolean;
  connected: boolean;
  onType: (s: string) => void;
  onErase: () => void;
  onClear: () => void;
  onToggleShift: () => void;
  onToggleLayout: () => void;
}) {
  const keyList = useMemo(
    () => [...(layout === "qwerty" ? QWERTY_KEYS : ABC_KEYS), ...(url ? URL_EXTRA : [])],
    [layout, url],
  );
  return (
    <>
      <div className="tv-osk-row" data-caps={caps || undefined} data-nav-memory>
        {caps && (
          <button
            className="tv-key tv-key-wide"
            aria-label="Shift"
            aria-pressed={upper}
            onClick={onToggleShift}
          >
            <ArrowUp size={24} />
          </button>
        )}
        <button className="tv-key tv-key-wide" onClick={() => onType(" ")}>
          Space
          {connected && <PadGlyph button="y" />}
        </button>
        <button className="tv-key tv-key-wide" onClick={onErase} aria-label="Delete">
          <Backspace size={26} />
          {connected && <PadGlyph button="x" />}
        </button>
        <button className="tv-key tv-key-wide" onClick={onClear}>
          Clear
        </button>
        <button
          className="tv-key tv-key-wide"
          onClick={onToggleLayout}
          aria-label={layout === "qwerty" ? "Switch to A-Z keyboard" : "Switch to QWERTY keyboard"}
        >
          {layout === "qwerty" ? "ABC" : "QWERTY"}
        </button>
      </div>
      <div className="tv-osk-keys" data-layout={layout} data-nav-memory>
        {keyList.map((k) => {
          const ch = upper ? k.toUpperCase() : k;
          return (
            <button
              key={k}
              className="tv-key"
              data-nav-default={k === (layout === "qwerty" ? "q" : "a") || undefined}
              onClick={() => onType(ch)}
            >
              {ch}
            </button>
          );
        })}
      </div>
    </>
  );
});
