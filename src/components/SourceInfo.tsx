import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { createPortal } from "react-dom";
import { useT } from "../lib/i18n";
import { sourceInfo, sourceInfoText, type InfoSection, type SourceInfoContext } from "../lib/playback";
import type { RankedStream } from "../lib/types";
import { useLayer } from "../lib/ui";
import { glideScroll, glideTarget } from "../tv/follow";
import { isMenuKey } from "../tv/menuKey";
import { useBack } from "../tv/shell";
import { playSound } from "../tv/sounds";
import { focusWhenReady } from "../tv/spatial";
import { Check, Close, Copy, Info, Play } from "./icons";
import { Button, IconButton } from "./ui/Button";
import { Tip } from "./ui/Tooltip";

const canCopy = () => typeof navigator !== "undefined" && typeof navigator.clipboard?.writeText === "function";

export interface SourceInfoRequest { title: string; sections: InfoSection[]; returnTo?: HTMLElement | null; }

/** One panel at a time per list: `show` opens it for a source, `panel` is what to render. */
export function useSourceInfo(tv = false) {
  const [request, setRequest] = useState<SourceInfoRequest | null>(null);
  const show = (r: RankedStream, title: string, ctx: SourceInfoContext, returnTo?: HTMLElement | null) =>
    setRequest({ title, sections: sourceInfo(r, ctx), returnTo });
  const close = () => {
    const back = request?.returnTo;
    setRequest(null);
    if (back) requestAnimationFrame(() => back.isConnected && back.focus({ preventScroll: true }));
  };
  return { show, close, open: !!request, panel: request ? <SourceInfoPanel key={request.title} request={request} onClose={close} tv={tv} /> : null };
}

function CopyButton({ text, tv }: { text: string; tv?: boolean }) {
  const t = useT();
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 2000);
    return () => window.clearTimeout(timer);
  }, [copied]);
  const copy = () => void navigator.clipboard.writeText(text).then(() => setCopied(true), () => setCopied(false));
  const label = copied ? t("common.copied") : t("common.copy");
  if (tv) return <Button variant="glass" className="tv-pill" onClick={copy}>{label}</Button>;
  return (
    <Tip content={label} closeOnPress={false} side="bottom">
      <IconButton label={label} onClick={copy}>{copied ? <Check size={20} /> : <Copy size={20} />}</IconButton>
    </Tip>
  );
}

const Sections = ({ sections }: { sections: InfoSection[] }) => (
  <>
    {sections.map((s) => (
      <section key={s.title} className="source-info-section">
        <h3 className="source-info-heading">{s.title}</h3>
        {s.table && (
          <div className="source-info-table-wrap">
            <table className="source-info-table">
              <thead><tr>{s.table.head.map((h) => <th key={h} scope="col">{h}</th>)}</tr></thead>
              <tbody>
                {s.table.rows.map((cells, i) => (
                  <tr key={i} data-na={cells[1] === "n/a" || undefined}>
                    <th scope="row">{cells[0]}</th>
                    {cells.slice(1).map((x, c) => <td key={c}>{x}</td>)}
                  </tr>
                ))}
              </tbody>
              <tfoot><tr><th scope="row">{s.table.total[0]}</th>{s.table.total.slice(1).map((x, c) => <td key={c}>{x}</td>)}</tr></tfoot>
            </table>
          </div>
        )}
        <dl>{s.rows.map((r, i) => <div key={`${r.label}-${i}`} className="source-info-row"><dt>{r.label}</dt><dd>{r.value}</dd></div>)}</dl>
      </section>
    ))}
  </>
);

export const SourceInfoPanel = ({ request, onClose, tv }: { request: SourceInfoRequest; onClose: () => void; tv?: boolean }) =>
  tv ? <TvPanel request={request} onClose={onClose} /> : <DesktopPanel request={request} onClose={onClose} />;

function DesktopPanel({ request, onClose }: { request: SourceInfoRequest; onClose: () => void }) {
  const t = useT();
  const root = useRef<HTMLDivElement>(null);
  useLayer(root, true, onClose);
  return createPortal(
    <div className="source-info" role="dialog" aria-modal="true" aria-labelledby="source-info-title" ref={root} tabIndex={-1} data-layer onClick={(e) => e.target === e.currentTarget && onClose()}>
      <div className="source-info-card">
        <header className="source-info-head">
          <div><h2 id="source-info-title" className="t-title2">{t("player.sources.infoTitle")}</h2><p className="t-caption muted">{request.title}</p></div>
          <div className="source-info-tools">
            {canCopy() && <CopyButton text={sourceInfoText(request.sections)} />}
            <Tip content={t("common.close")} shortcut="Esc" side="bottom"><IconButton label={t("common.close")} onClick={onClose} autoFocus><Close size={20} /></IconButton></Tip>
          </div>
        </header>
        <div className="source-info-body" data-testid="source-info-body"><Sections sections={request.sections} /></div>
      </div>
    </div>,
    document.body,
  );
}

function TvPanel({ request, onClose }: { request: SourceInfoRequest; onClose: () => void }) {
  const t = useT();
  const ref = useRef<HTMLDivElement>(null);
  useBack(true, () => { playSound("back"); onClose(); });
  useEffect(() => focusWhenReady(ref.current), []);
  return createPortal(
    <div className="tv-panel tv-sources tv-source-info source-info" ref={ref} data-nav-scope role="dialog" aria-label={t("player.sources.infoTitle")}>
      <header className="tv-sources-head"><h2 className="tv-heading">{t("player.sources.infoTitle")}</h2><p className="tv-sources-sub">{request.title}</p></header>
      <div
        className="tv-scroll tv-sources-list source-info-body" data-testid="source-info-body" data-nav-scroll tabIndex={0} data-nav-default
        onKeyDown={(e) => {
          if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
          const el = e.currentTarget;
          const down = e.key === "ArrowDown";
          e.preventDefault();
          e.stopPropagation();
          if (e.target !== el) return void (down || el.focus({ preventScroll: true }));
          if (down ? el.scrollTop + el.clientHeight >= el.scrollHeight - 4 : el.scrollTop <= 0) {
            if (down) el.querySelector<HTMLElement>(".source-info-actions button")?.focus();
            return;
          }
          glideScroll(el, "y", (glideTarget(el, "y") ?? el.scrollTop) + (down ? 1 : -1) * el.clientHeight * 0.4);
        }}
      >
        <Sections sections={request.sections} />
        {canCopy() && <div className="source-info-actions"><CopyButton text={sourceInfoText(request.sections)} tv /></div>}
      </div>
    </div>,
    document.body,
  );
}

const EDGE = 24;
const GAP = 16;

/** A TV source row's menu: Info first, then Play. */
export function TvSourceMenu({ anchor, onInfo, onPlay, onClose }: { anchor: HTMLElement; onInfo: () => void; onPlay: () => void; onClose: () => void }) {
  const t = useT();
  const ref = useRef<HTMLDivElement>(null);
  useBack(true, () => { playSound("back"); onClose(); });
  useEffect(() => { playSound("select"); return focusWhenReady(ref.current); }, []);
  const [place, setPlace] = useState<{ left: number; top: number } | null>(null);
  useLayoutEffect(() => {
    const menu = ref.current;
    if (!menu) return;
    const box = document.body.getBoundingClientRect();
    const row = anchor.getBoundingClientRect();
    const below = row.bottom - box.top + GAP;
    const top = below + menu.offsetHeight <= box.height - EDGE ? below : row.top - box.top - GAP - menu.offsetHeight;
    setPlace({ left: Math.max(EDGE, Math.min(row.left - box.left, box.width - menu.offsetWidth - EDGE)), top: Math.max(EDGE, top) });
  }, [anchor]);
  return createPortal(
    <div className="tv-card-menu-layer tv-source-menu-layer" data-dim onClick={(e) => e.target === e.currentTarget && onClose()}>
      <div
        ref={ref} className="tv-card-menu tv-source-menu" data-nav-scope role="menu" aria-label={t("player.sources.optionsAria")}
        onKeyDownCapture={(e) => e.key === "Enter" && e.repeat && e.preventDefault()}
        onKeyDown={(e) => {
          if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
          e.preventDefault();
          e.stopPropagation();
          const items = [...e.currentTarget.querySelectorAll<HTMLElement>(".tv-card-menu-item")];
          const i = items.indexOf(document.activeElement as HTMLElement);
          items[Math.max(0, Math.min(items.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)))]?.focus();
        }}
        style={place ? { left: place.left, top: place.top } : { visibility: "hidden" }}
      >
        <div className="tv-card-menu-group">
          <button className="tv-card-menu-item" role="menuitem" data-nav-default onClick={onInfo}><span>{t("player.sources.info")}</span><Info size={24} /></button>
          <button className="tv-card-menu-item" role="menuitem" onClick={onPlay}><span>{t("player.sources.playThisSource")}</span><Play size={24} /></button>
        </div>
      </div>
    </div>,
    document.body,
  );
}

const HOLD_OK_MS = 500;

export function useSourceRowPress({ onPick, onInfo, onMenu }: { onPick: () => void; onInfo: (anchor: HTMLElement) => void; onMenu?: (anchor: HTMLElement) => void }) {
  const hold = useRef<{ timer: number; fired: boolean } | null>(null);
  const stop = () => { if (hold.current) window.clearTimeout(hold.current.timer); hold.current = null; };
  useEffect(() => stop, []);
  return {
    onContextMenu: (e: MouseEvent<HTMLElement>) => { e.preventDefault(); e.stopPropagation(); (onMenu ?? onInfo)(e.currentTarget); },
    onKeyDown: onMenu ? (e: KeyboardEvent<HTMLElement>) => {
      const el = e.currentTarget;
      if (isMenuKey(e)) { e.preventDefault(); e.stopPropagation(); onMenu(el); return; }
      if (e.key !== "Enter" || !e.isTrusted) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.repeat || hold.current) return;
      const h = { fired: false, timer: 0 };
      h.timer = window.setTimeout(() => { h.fired = true; onMenu(el); }, HOLD_OK_MS);
      hold.current = h;
    } : undefined,
    onKeyUp: onMenu ? (e: KeyboardEvent<HTMLElement>) => {
      const h = hold.current;
      if (e.key !== "Enter" || !h) return;
      stop();
      if (!h.fired) onPick();
    } : undefined,
    onBlur: stop,
  };
}
