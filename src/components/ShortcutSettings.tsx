import { useEffect, useRef, useState } from "react";
import { useT } from "../lib/i18n";
import { ACTIONS, DEFAULT_BINDINGS, GROUPS, MAX_BINDINGS, RESERVED, bind, comboLabel, comboOf, englishActionLabel, resetBindings, unbind, useBindings, type Action } from "../lib/settings";
import { Close, Plus, Reset } from "./icons";
import { Button } from "./ui/Button";
import { SearchField } from "./ui/SearchField";
import { Tip } from "./ui/Tooltip";

export function ShortcutSettings() {
  const t = useT();
  const bindings = useBindings();
  const [query, setQuery] = useState("");
  const customized = ACTIONS.some((a) => bindings[a.id].join() !== DEFAULT_BINDINGS[a.id].join());
  const q = query.trim().toLowerCase();
  const matches = (a: (typeof ACTIONS)[number]) =>
    !q ||
    a.label.toLowerCase().includes(q) ||
    englishActionLabel(a.id).toLowerCase().includes(q) ||
    bindings[a.id].some((c) => comboLabel(c).join(" ").toLowerCase().includes(q) || c.toLowerCase().includes(q));

  return (
    <section className="settings-group" data-setting="shortcuts">
      <h2 className="settings-group-title">{t("settings.controls.shortcuts.title")}</h2>
      <div className="shortcut-toolbar">
        <SearchField className="shortcut-search" value={query} onChange={setQuery} label={t("settings.controls.shortcuts.searchPlaceholder")} placeholder={t("settings.controls.shortcuts.searchPlaceholder")} />
        <Button disabled={!customized} onClick={() => resetBindings()}><Reset size={15} /> {t("settings.controls.shortcuts.resetAll")}</Button>
      </div>
      {GROUPS.map((g) => {
        const actions = ACTIONS.filter((a) => a.group === g.id && matches(a));
        if (!actions.length) return null;
        return (
          <div key={g.id} className="shortcut-group">
            <h3 className="shortcut-group-title">{g.label}</h3>
            <div className="settings-card">{actions.map((a) => <ShortcutRow key={a.id} action={a.id} label={a.label} />)}</div>
          </div>
        );
      })}
      {GROUPS.every((g) => !ACTIONS.some((a) => a.group === g.id && matches(a))) && <p className="settings-footer">{t("settings.controls.shortcuts.noMatch", { query: query.trim() })}</p>}
      <p className="settings-footer">{t("settings.controls.shortcuts.footer")}</p>
    </section>
  );
}

const actionLabel = (id: Action) => ACTIONS.find((a) => a.id === id)?.label ?? id;
const heldModifiers = (e: KeyboardEvent) => [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Meta"].filter(Boolean) as string[];

function ShortcutRow({ action, label }: { action: Action; label: string }) {
  const t = useT();
  const combos = useBindings()[action];
  const [capturing, setCapturing] = useState<number | null>(null);
  const [held, setHeld] = useState<string[]>([]);
  const [note, setNote] = useState<string | null>(null);
  const rowRef = useRef<HTMLDivElement>(null);
  const restoreTarget = useRef<{ kind: "slot"; slot: number } | { kind: "add" } | null>(null);
  const changed = combos.join() !== DEFAULT_BINDINGS[action].join();

  useEffect(() => {
    if (capturing != null || !restoreTarget.current) return;
    const target = restoreTarget.current;
    restoreTarget.current = null;
    const row = rowRef.current;
    if (!row) return;
    const primary = target.kind === "add" ? "[data-add]" : `button.shortcut-combo[data-slot="${target.slot}"]`;
    const fallback = `button.shortcut-combo[data-slot="${Math.max(0, combos.length - 1)}"]`;
    (row.querySelector<HTMLButtonElement>(primary) ?? row.querySelector<HTMLButtonElement>(fallback))?.focus({ preventScroll: true });
  }, [capturing, combos.length]);

  useEffect(() => {
    if (capturing == null) return;
    setHeld([]);
    const finishTo = (target: { kind: "slot"; slot: number } | { kind: "add" }) => { restoreTarget.current = target; setCapturing(null); };
    const onKey = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") return finishTo(capturing >= combos.length ? { kind: "add" } : { kind: "slot", slot: capturing });
      if ((e.key === "Backspace" || e.key === "Delete") && !e.ctrlKey && !e.altKey) {
        if (capturing < combos.length) unbind(action, capturing);
        return finishTo({ kind: "slot", slot: Math.max(0, Math.min(capturing, combos.length - 2)) });
      }
      const combo = comboOf(e);
      if (!combo) return setHeld(heldModifiers(e));
      if (RESERVED.has(e.key)) return setNote(t("settings.controls.shortcuts.reserved", { combo: comboLabel(combo).join("+") }));
      const stolen = bind(action, capturing, combo);
      setNote(stolen ? t("settings.controls.shortcuts.removedFrom", { action: actionLabel(stolen) }) : null);
      finishTo({ kind: "slot", slot: capturing });
    };
    const onUp = (e: KeyboardEvent) => setHeld(heldModifiers(e));
    const cancel = () => setCapturing(null);
    const onDown = (e: PointerEvent) => { if (!(e.target as Element | null)?.closest?.(".shortcut-capture")) cancel(); };
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("keyup", onUp, true);
    window.addEventListener("blur", cancel);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("keyup", onUp, true);
      window.removeEventListener("blur", cancel);
    };
  }, [capturing, action, combos.length, t]);

  const start = (i: number) => (setNote(null), setCapturing(capturing === i ? null : i));
  const cancelCapture = (i: number) => { restoreTarget.current = i >= combos.length ? { kind: "add" } : { kind: "slot", slot: i }; setCapturing(null); };
  const adding = capturing === combos.length;

  return (
    <div ref={rowRef} className="shortcut-row" data-capturing={capturing != null || undefined}>
      <span className="shortcut-text">
        <span className="shortcut-label">
          {label}
          {changed && <Tip content={t("settings.controls.shortcuts.modified")} side="top"><span className="shortcut-modified" tabIndex={0} aria-label={t("settings.controls.shortcuts.modified")} /></Tip>}
        </span>
        {note && <span className="shortcut-when" data-note="">{note}</span>}
      </span>
      <span className="shortcut-keys">
        {changed && capturing == null && (
          <Tip content={t("settings.subtitles.resetStyle")} side="top">
            <button className="shortcut-tool" aria-label={t("settings.controls.shortcuts.resetAria", { action: label })} onClick={() => (setNote(null), resetBindings(action))}><Reset size={14} /></button>
          </Tip>
        )}
        {combos.length < MAX_BINDINGS && capturing == null && (
          <Tip content={t("settings.controls.shortcuts.add")} side="top">
            <button data-add="" className="shortcut-tool" aria-label={t("settings.controls.shortcuts.addAria", { action: label })} onClick={() => start(combos.length)}><Plus size={14} /></button>
          </Tip>
        )}
        {combos.length === 0 && !adding && <button className="shortcut-combo" data-empty data-slot={0} onClick={() => start(0)}>{t("settings.controls.shortcuts.notSet")}</button>}
        {combos.map((combo, i) => (
          <span key={combo} className="shortcut-slot">
            {i > 0 && <span className="shortcut-or">{t("settings.controls.shortcuts.or")}</span>}
            {capturing === i ? <Capture held={held} onCancel={() => cancelCapture(i)} /> : (
              <Tip content={t("settings.controls.shortcuts.clickToChange")} side="top">
                <button className="shortcut-combo" data-slot={i} aria-label={t("settings.controls.shortcuts.changeAria", { action: label, combo: comboLabel(combo).join(" ") })} onClick={() => start(i)}>
                  <span className="keycaps">{comboLabel(combo).map((k, ki) => <kbd key={ki} className="keycap">{k}</kbd>)}</span>
                </button>
              </Tip>
            )}
          </span>
        ))}
        {adding && (
          <span className="shortcut-slot">
            {combos.length > 0 && <span className="shortcut-or">{t("settings.controls.shortcuts.or")}</span>}
            <Capture held={held} onCancel={() => cancelCapture(combos.length)} />
          </span>
        )}
      </span>
    </div>
  );
}

function Capture({ held, onCancel }: { held: string[]; onCancel: () => void }) {
  const t = useT();
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => { ref.current?.focus({ preventScroll: true }); }, []);
  return (
    <span ref={ref} className="shortcut-combo shortcut-capture" tabIndex={-1} role="status">
      {held.length ? <span className="keycaps">{held.map((k) => <kbd key={k} className="keycap">{k}</kbd>)}<span className="keycap keycap-ghost">…</span></span> : t("settings.controls.shortcuts.pressKeys")}
      <button className="shortcut-capture-cancel" aria-label={t("common.cancel")} onMouseDown={(e) => e.preventDefault()} onClick={onCancel}><Close size={12} strokeWidth={2.5} /></button>
    </span>
  );
}
