import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ArrowUp, Backspace } from "../components/icons";
import { TV_OSK_EVENT, useGamepadConnected, type TvOskKey } from "./gamepad";
import { playSound } from "./sounds";
import { PadGlyph } from "./TvChrome";

const ABC_KEYS = [..."abcdefghijklmnopqrstuvwxyz1234567890'-"];
const QWERTY_KEYS = [..."1234567890qwertyuiopasdfghjkl'zxcvbnm-"];
const URL_EXTRA = [":", "/", "."];
const LAYOUT_STORAGE = "polar.tvKeyboardLayout";

const readLayout = (): "qwerty" | "abc" => { try { return localStorage.getItem(LAYOUT_STORAGE) === "abc" ? "abc" : "qwerty"; } catch { return "qwerty"; } };

export function TvKeyboard({
  text, onChange, onSubmit, placeholder, active, max = 60, caps = false, url = false,
}: {
  text: string; onChange: (text: string) => void; onSubmit?: () => void; placeholder: string;
  active: boolean; max?: number; caps?: boolean; url?: boolean;
}) {
  const field = useRef<HTMLDivElement>(null);
  const keys = useRef<HTMLDivElement>(null);
  const refs = useRef({ onSubmit, text, onChange });
  refs.current = { onSubmit, text, onChange };

  const [shift, setShift] = useState(false);
  const [layout, setLayout] = useState<"qwerty" | "abc">(readLayout);
  const toggleLayout = () =>
    setLayout((prev) => {
      const next = prev === "qwerty" ? "abc" : "qwerty";
      try { localStorage.setItem(LAYOUT_STORAGE, next); } catch {}
      return next;
    });

  const keyList = [...(layout === "qwerty" ? QWERTY_KEYS : ABC_KEYS), ...(url ? URL_EXTRA : [])];
  const upper = caps && (text === "" || text.endsWith(" ")) !== shift;
  const set = (t: string) => refs.current.onChange(t.slice(0, max));
  const type = (s: string) => { set(refs.current.text + s); setShift(false); };
  const erase = () => set(refs.current.text.slice(0, -1));
  const connected = useGamepadConnected();

  useLayoutEffect(() => { if (field.current) field.current.scrollLeft = field.current.scrollWidth; }, [text]);

  useEffect(() => {
    if (!active) return;
    const onOsk = (e: Event) => {
      const button = (e as CustomEvent<TvOskKey>).detail;
      if (button === "y") {
        if (refs.current.text.length >= max) return playSound("edge");
        type(" ");
        playSound("select");
      } else if (button === "x") {
        if (!refs.current.text) return playSound("edge");
        erase();
        playSound("back");
      }
    };
    window.addEventListener(TV_OSK_EVENT, onOsk);
    return () => window.removeEventListener(TV_OSK_EVENT, onOsk);
  }, [active, max]);

  useEffect(() => {
    if (!active) return;
    const toField = () => { if (keys.current?.contains(document.activeElement)) field.current?.focus({ preventScroll: true }); };
    const allowed = url ? /^[\p{L}\p{N} '&:./?=_~%+,-]$/u : /^[\p{L}\p{N} '&:-]$/u;
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.key.length === 1 && allowed.test(e.key)) { e.preventDefault(); type(caps || url ? e.key : e.key.toLowerCase()); toField(); }
      else if (e.key === "Backspace" && refs.current.text) { e.preventDefault(); erase(); toField(); }
      else if (e.key === "Enter" && document.activeElement === field.current && refs.current.onSubmit) { e.preventDefault(); refs.current.onSubmit(); }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [active, caps, url, max]);

  return (
    <>
      <div ref={field} className="tv-search-field" tabIndex={-1} role="textbox" aria-label={placeholder} aria-live="polite" data-nav-keep>
        {text ? <span>{text}</span> : <span className="tv-caret" aria-hidden />}
        {text ? <span className="tv-caret" aria-hidden /> : <span className="tv-search-placeholder">{placeholder}</span>}
      </div>
      <div ref={keys} className="tv-osk-keyboard">
        <div className="tv-osk-row" data-caps={caps || undefined} data-nav-memory>
          {caps && <button className="tv-key tv-key-wide" aria-label="Shift" aria-pressed={upper} onClick={() => setShift((s) => !s)}><ArrowUp size={24} /></button>}
          <button className="tv-key tv-key-wide" onClick={() => type(" ")}>Space{connected && <PadGlyph button="y" />}</button>
          <button className="tv-key tv-key-wide" onClick={erase} aria-label="Delete"><Backspace size={26} />{connected && <PadGlyph button="x" />}</button>
          <button className="tv-key tv-key-wide" onClick={() => set("")}>Clear</button>
          <button className="tv-key tv-key-wide" onClick={toggleLayout} aria-label={layout === "qwerty" ? "Switch to A-Z keyboard" : "Switch to QWERTY keyboard"}>
            {layout === "qwerty" ? "ABC" : "QWERTY"}
          </button>
        </div>
        <div className="tv-osk-keys" data-layout={layout} data-nav-memory>
          {keyList.map((k) => {
            const ch = upper ? k.toUpperCase() : k;
            return <button key={k} className="tv-key" data-nav-default={k === (layout === "qwerty" ? "q" : "a") || undefined} onClick={() => type(ch)}>{ch}</button>;
          })}
        </div>
      </div>
    </>
  );
}
