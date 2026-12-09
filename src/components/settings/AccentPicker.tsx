import { useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from "react";
import { useT } from "../../lib/i18n";
import { useSettings, useUpdateSettings } from "../../lib/net";
import { ACCENT_THEME, ACCENTS, resolveAccent, schemeStyle, type ColorScheme, type ColorSchemeSetting } from "../../lib/theme";
import { useFormFactor } from "../../lib/ui";
import { appleCornerOffsetPath, maskStyle, useAppleCorners } from "../../lib/ui/cornerSmoothing";
import { Brightness, Desktop, Moon, PaintBrush } from "../icons";
import { Swatches } from "../player/SubtitleSettings";
import { FamilyTray, SmoothStroke } from "./FamilyTray";
import { Card, PhoneChoiceButton, PickRow } from "./rows";

const SCHEME_KEYS: { id: ColorSchemeSetting; key: "common.system" | "settings.appearance.colorScheme.light" | "settings.appearance.colorScheme.dark" }[] = [
  { id: "system", key: "common.system" },
  { id: "light", key: "settings.appearance.colorScheme.light" },
  { id: "dark", key: "settings.appearance.colorScheme.dark" },
];
const SCHEME_ICONS: Record<ColorSchemeSetting, typeof Moon> = { system: Desktop, light: Brightness, dark: Moon };

const ACCENT_LABEL_KEYS = {
  "#5E5CE6": "settings.appearance.accent.indigo",
  "#0A84FF": "settings.appearance.accent.blue",
  "#64D2FF": "settings.appearance.accent.teal",
  "#30D158": "settings.appearance.accent.green",
  "#FFD60A": "settings.appearance.accent.yellow",
  "#FF9F0A": "settings.appearance.accent.orange",
  "#FF453A": "settings.appearance.accent.red",
  "#FF375F": "settings.appearance.accent.pink",
  "#BF5AF2": "settings.appearance.accent.purple",
  "#8E8E93": "settings.appearance.accent.graphite",
} as const;

type AccentLabelKey = (typeof ACCENT_LABEL_KEYS)[keyof typeof ACCENT_LABEL_KEYS] | "settings.appearance.accent.custom";

function accentLabelKey(hex: string): AccentLabelKey {
  const upper = hex.toUpperCase() as keyof typeof ACCENT_LABEL_KEYS;
  return ACCENT_LABEL_KEYS[upper] ?? "settings.appearance.accent.custom";
}

export function AccentPicker() {
  const t = useT();
  const { data } = useSettings();
  const update = useUpdateSettings();
  const phone = useFormFactor().form === "phone";
  const [tray, setTray] = useState<"scheme" | "accent" | null>(null);
  if (!data) return null;

  const schemes = SCHEME_KEYS.map((s) => ({ id: s.id, label: t(s.key) }));
  const accents = ACCENTS.map((a) => ({ value: a.value, label: t(accentLabelKey(a.value)) }));
  const accent = resolveAccent(data);
  const pickAccent = (hex: string) => { const value = hex.toUpperCase(); if (value !== accent || data.theme !== ACCENT_THEME) update.mutate({ theme: ACCENT_THEME, accentColor: value }); };
  const schemeSetting = data.colorScheme ?? "dark";
  const pickScheme = (id: ColorSchemeSetting) => id !== schemeSetting && update.mutate({ colorScheme: id });
  const colorSchemeTitle = t("settings.appearance.colorScheme.title");
  const accentTitle = t("settings.appearance.accent.title");

  if (phone) {
    return (
      <>
        <Card title={t("settings.appearance.coloursHeading")}>
          <PhoneChoiceButton data-setting="colorScheme" lead={<Moon className="settings-row-icon" size={20} />} title={colorSchemeTitle} value={schemes.find((s) => s.id === schemeSetting)?.label ?? t("settings.appearance.colorScheme.dark")} open={tray === "scheme"} onClick={() => setTray("scheme")} />
          <PhoneChoiceButton data-setting="accentColor" lead={<PaintBrush className="settings-row-icon" size={20} />} title={accentTitle} value={<><span className="ft-swatch-dot" style={{ background: accent }} aria-hidden />{t(accentLabelKey(accent))}</>} open={tray === "accent"} onClick={() => setTray("accent")} />
        </Card>
        <FamilyTray open={tray === "scheme"} onClose={() => setTray(null)} title={colorSchemeTitle} stepKey="scheme">
          <div className="ft-scheme-tiles" role="radiogroup" aria-label={colorSchemeTitle}>
            {schemes.map((s) => <SmoothSchemeTile key={s.id} selected={s.id === schemeSetting} label={s.label} icon={SCHEME_ICONS[s.id]} onClick={() => pickScheme(s.id)} />)}
          </div>
        </FamilyTray>
        <FamilyTray open={tray === "accent"} onClose={() => setTray(null)} title={accentTitle} stepKey="accent">
          <AccentGrid value={accent} options={accents} onPick={pickAccent} />
          <div className="ft-actions ft-picker-foot"><button type="button" className="ft-pill ft-pill-cta" onClick={() => setTray(null)}>{t("common.done")}</button></div>
        </FamilyTray>
      </>
    );
  }

  return (
    <>
      <section className="settings-group theme-picker" data-setting="colorScheme">
        <h2 className="settings-group-title">{colorSchemeTitle}</h2>
        <div className="settings-card">
          <TileGrid
            label={colorSchemeTitle} className="theme-grid scheme-grid" items={schemes} chosen={schemes.findIndex((s) => s.id === schemeSetting)} onChoose={(s) => pickScheme(s.id)}
            render={(s) => (
              <>
                {s.id === "system" ? <span className="scheme-split"><SchemeThumb accent={accent} scheme="light" /><SchemeThumb accent={accent} scheme="dark" /></span> : <SchemeThumb accent={accent} scheme={s.id} />}
                <span className="theme-tile-name">{s.label}</span>
              </>
            )}
          />
        </div>
      </section>
      <Card>
        <PickRow data-setting="accentColor" title={accentTitle}><Swatches value={accent} options={accents} onChange={pickAccent} label={accentTitle} /></PickRow>
      </Card>
    </>
  );
}

function AccentGrid({ value, options, onPick }: { value: string; options: { value: string; label: string }[]; onPick: (hex: string) => void }) {
  const t = useT();
  const custom = !options.some((a) => a.value === value);
  const timer = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return (
    <div className="ft-accent-grid" role="radiogroup" aria-label={t("settings.appearance.accent.title")}>
      {options.map((a) => (
        <button key={a.value} type="button" role="radio" aria-checked={a.value === value} className="ft-accent-tile" style={{ "--swatch": a.value } as CSSProperties} onClick={() => onPick(a.value)}>
          <span className="ft-accent-dot" aria-hidden />{a.label}
        </button>
      ))}
      <label className="ft-accent-tile ft-accent-custom" role="radio" aria-checked={custom} data-custom={custom} style={custom ? ({ "--swatch": value } as CSSProperties) : undefined}>
        <span className="ft-accent-dot" aria-hidden />{t("settings.appearance.accent.custom")}
        <input type="color" aria-label={t("settings.appearance.accent.customAria")} value={custom ? value.toLowerCase() : "#ff7a59"} onChange={(e) => { const hex = e.target.value; window.clearTimeout(timer.current); timer.current = window.setTimeout(() => onPick(hex), 120); }} />
      </label>
    </div>
  );
}

const RING_OUT = 6, RING_W = 3, TILE_RADIUS = 14;

function SmoothSchemeTile({ selected, label, icon: Icon, onClick }: { selected: boolean; label: string; icon: typeof Moon; onClick: () => void }) {
  const ref = useRef<HTMLButtonElement>(null);
  const corners = useAppleCorners(ref, TILE_RADIUS, 60);
  return (
    <span className="ft-scheme-slot">
      <button ref={ref} type="button" role="radio" aria-checked={selected} className={`ft-scheme-tile${selected ? " is-selected" : ""}`} style={maskStyle(corners.mask)} onClick={onClick}>
        <Icon size={28} /><span>{label}</span>
        {!selected && <SmoothStroke corners={corners} inset={0.85} stroke="var(--ft-tile-rim)" width={1.25} />}
      </button>
      {corners.active && <SelectedRing width={corners.width} height={corners.height} on={selected} />}
    </span>
  );
}

function SelectedRing({ width, height, on }: { width: number; height: number; on: boolean }) {
  const w = width + RING_OUT * 2, h = height + RING_OUT * 2;
  const d = appleCornerOffsetPath({ width, height, radius: TILE_RADIUS, smoothing: 60, offset: RING_OUT - RING_W / 2, shift: RING_OUT });
  const mask = `url("data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><path d="${d}" fill="none" stroke="#000" stroke-width="${RING_W}"/></svg>`)}")`;
  return <span className="ft-scheme-ring" data-on={on || undefined} aria-hidden style={{ maskImage: mask, WebkitMaskImage: mask, inset: -RING_OUT }} />;
}

function TileGrid<T>({ label, className, items, chosen, onChoose, render }: { label: string; className: string; items: T[]; chosen: number; onChoose: (item: T) => void; render: (item: T) => ReactNode }) {
  const grid = useRef<HTMLDivElement>(null);
  const at = Math.max(0, chosen);
  const onKeyDown = (e: KeyboardEvent) => {
    const columns = grid.current ? getComputedStyle(grid.current).gridTemplateColumns.split(" ").length : 1;
    const moves: Record<string, number> = { ArrowRight: at + 1, ArrowLeft: at - 1, ArrowDown: at + columns, ArrowUp: at - columns, Home: 0, End: items.length - 1 };
    if (!(e.key in moves)) return;
    const next = Math.min(items.length - 1, Math.max(0, moves[e.key]));
    e.preventDefault(); e.stopPropagation();
    onChoose(items[next]);
    grid.current?.querySelectorAll<HTMLElement>("[role=radio]")[next]?.focus();
  };
  return (
    <div className={className} role="radiogroup" aria-label={label} ref={grid} onKeyDown={onKeyDown}>
      {items.map((item, i) => <button key={i} type="button" role="radio" aria-checked={i === chosen} tabIndex={i === at ? 0 : -1} className="theme-tile" onClick={() => onChoose(item)}>{render(item)}</button>)}
    </div>
  );
}

const SchemeThumb = ({ accent, scheme }: { accent: string; scheme: ColorScheme }) => (
  <span className={`theme-thumb themed scheme-${scheme}`} style={schemeStyle(accent, scheme) as CSSProperties} aria-hidden>
    <span className="theme-thumb-side" />
    <span className="theme-thumb-page"><span className="theme-thumb-line" /><span className="theme-thumb-line theme-thumb-line-short" /><span className="theme-thumb-pill" /><span className="theme-thumb-field" /></span>
  </span>
);
