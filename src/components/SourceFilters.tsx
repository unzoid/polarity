import { memo, useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";
import { SORTS, type SourceFilters } from "../lib/playback";
import type { SourceSort } from "../lib/types";
import { Dropdown } from "./Dropdown";
import { Close, Filters, Search } from "./icons";
import { Segmented } from "./Segmented";
import { IconButton } from "./ui/Button";
import { Chip } from "./ui/Chip";
import { PopoverPopup, PopoverRoot, PopoverTrigger } from "./ui/Popover";
import { SearchField } from "./ui/SearchField";

export const SourceFilterBar = memo(function SourceFilterBar({ f, tv = false, note }: { f: SourceFilters; tv?: boolean; note?: string }) {
  if (!f.total) return null;
  return tv ? <TvBar f={f} note={note} /> : <DesktopBar f={f} note={note} />;
});

const SIZE_PRESETS: { label: string; range: [number, number] | null }[] = [
  { label: "Any size", range: null },
  { label: "Under 2 GB", range: [0, 2] },
  { label: "2–8 GB", range: [2, 8] },
  { label: "8–20 GB", range: [8, 20] },
  { label: "Over 20 GB", range: [20, 10_000] },
];
const sameRange = (a: [number, number] | null, b: [number, number] | null) => a?.[0] === b?.[0] && a?.[1] === b?.[1];
const sizeLabel = (r: [number, number] | null) => SIZE_PRESETS.find((p) => sameRange(p.range, r))?.label ?? (r ? `${r[0]}–${r[1]} GB` : "Any size");

export interface SourceFilterChip { key: string; label: string; count?: number; on: boolean; pick: () => void }
export interface SourceFilterSection { label: string; chips: SourceFilterChip[] }

function facetSection<K extends string>(
  label: string,
  allLabel: string,
  items: { key: K; label: string; count: number }[],
  active: K | null,
  set: (v: K | null) => void,
  labelOf?: (item: { key: K; label: string }) => string,
): SourceFilterSection {
  return {
    label,
    chips: [
      { key: "", label: allLabel, on: !active, pick: () => set(null) },
      ...items.map((x) => ({ key: x.key, label: labelOf ? labelOf(x) : x.label, count: x.count, on: active === x.key, pick: () => set(active === x.key ? null : x.key) })),
    ],
  };
}

export function sourceFilterSections(f: SourceFilters, withQuality: boolean): SourceFilterSection[] {
  const { filter, facets } = f;
  const out: SourceFilterSection[] = [
    { label: "Sort", chips: (Object.keys(SORTS) as SourceSort[]).map((k) => ({ key: k, label: SORTS[k], on: f.sort === k, pick: () => f.setSort(k) })) },
  ];
  if (withQuality && facets.res.length > 1)
    out.push(facetSection("Quality", "Any", facets.res, filter.res, (res) => f.set({ res }), (r) => (r.key === f.screenRes ? `${r.label} ★` : r.label)));
  if (withQuality && facets.addons.length > 1) out.push(facetSection("Add-on", "All", facets.addons, filter.addon, (addon) => f.set({ addon })));
  if (facets.langs.length > 1) out.push(facetSection("Audio", "Any", facets.langs, filter.lang, (lang) => f.set({ lang })));
  if (facets.sources.length > 1) out.push(facetSection("Source", "Any", facets.sources, filter.source, (source) => f.set({ source })));
  if (facets.maxGb > 2)
    out.push({
      label: "Size",
      chips: SIZE_PRESETS.filter((p) => !p.range || p.range[0] < facets.maxGb).map((p) => ({
        key: p.label,
        label: p.label,
        on: sameRange(filter.size, p.range),
        pick: () => f.set({ size: sameRange(filter.size, p.range) ? null : p.range }),
      })),
    });
  if (facets.tags.length > 0)
    out.push({
      label: "Features",
      chips: facets.tags.map((t) => ({ key: t.key, label: t.label, count: filter.tags.includes(t.key) ? undefined : t.count, on: filter.tags.includes(t.key), pick: () => f.toggleTag(t.key) })),
    });
  return out;
}

export function activeSourceFilters(f: SourceFilters) {
  const { filter, facets } = f;
  return [
    ...(filter.lang ? [{ key: "lang", label: facets.langs.find((l) => l.key === filter.lang)?.label ?? filter.lang, clear: () => f.set({ lang: null }) }] : []),
    ...(filter.source ? [{ key: "source", label: filter.source, clear: () => f.set({ source: null }) }] : []),
    ...(filter.size ? [{ key: "size", label: sizeLabel(filter.size), clear: () => f.set({ size: null }) }] : []),
    ...filter.tags.map((t) => ({ key: `tag:${t}`, label: facets.tags.find((x) => x.key === t)?.label ?? t, clear: () => f.toggleTag(t) })),
  ];
}

/** Mounted only while `Base.Portal` keeps the popover open or exiting, avoiding eager section/chip allocations when closed. */
function FilterPopoverBody({ f, note }: { f: SourceFilters; note?: string }) {
  return (
    <>
      {sourceFilterSections(f, false).map((s) => (
        <ChipRow key={s.label} {...s} collapsible />
      ))}
      {note && <p className="srcf-popover-note">{note}</p>}
    </>
  );
}

function DesktopBar({ f, note }: { f: SourceFilters; note?: string }) {
  const { filter, facets } = f;
  const active = useMemo(() => activeSourceFilters(f), [f]);
  const resOptions = useMemo(
    () =>
      facets.res.length > 1
        ? [{ id: "all", label: "All" }, ...facets.res.map((r) => ({ id: r.key as string, label: r.key === "other" ? "SD" : r.label }))]
        : null,
    [facets.res],
  );
  const addonOptions = useMemo(
    () =>
      facets.addons.length > 1
        ? [{ value: "", label: "All add-ons" }, ...facets.addons.map((a) => ({ value: a.key, label: `${a.label} · ${a.count}` }))]
        : null,
    [facets.addons],
  );
  const setRes = useCallback((v: string) => f.set({ res: v === "all" ? null : (v as typeof filter.res) }), [f.set]);
  const setAddon = useCallback((v: string) => f.set({ addon: v || null }), [f.set]);
  const clearActive = useCallback(() => f.set({ lang: null, size: null, source: null, tags: [] }), [f.set]);

  return (
    <div className="srcf">
      <div className="srcf-bar">
        {resOptions ? (
          <Segmented label="Picture quality" value={filter.res ?? "all"} onChange={setRes} options={resOptions} />
        ) : (
          <span />
        )}
        {addonOptions && (
          <span className="srcf-addon">
            <Dropdown label="Add-on" value={filter.addon ?? ""} onChange={setAddon} options={addonOptions} />
          </span>
        )}
        <PopoverRoot>
          <PopoverTrigger className="srcf-filters pressable" aria-label={active.length ? `Filters, ${active.length} on` : "Filters"}>
            <Filters size={16} strokeWidth={2} />
            <span className="srcf-filters-label">Filters</span>
            {active.length > 0 && <span className="srcf-filters-count tabular">{active.length}</span>}
          </PopoverTrigger>
          <PopoverPopup className="srcf-popover" sideOffset={8} align="end">
            <FilterPopoverBody f={f} note={note} />
          </PopoverPopup>
        </PopoverRoot>
      </div>
      {active.length > 0 && (
        <div className="srcf-active" role="group" aria-label="Filters on">
          {active.map((a) => (
            <Chip key={a.key} variant="tag" pressed onClick={a.clear} aria-label={`Remove ${a.label}`}>
              {a.label}
              <Close size={12} />
            </Chip>
          ))}
          <button className="srcf-clear" onClick={clearActive}>Clear All</button>
        </div>
      )}
    </div>
  );
}

function TvBar({ f, note }: { f: SourceFilters; note?: string }) {
  const [sort, ...rest] = sourceFilterSections(f, true);
  return (
    <div className="srcf srcf-tv" data-nav-memory data-nav-group>
      {[...rest, sort].map((s) => <TvChipRow key={s.label} {...s} />)}
      {note && <p className="srcf-tv-note t-caption">{note}</p>}
    </div>
  );
}

function TvChipRow({ label, chips }: SourceFilterSection) {
  const [open, setOpen] = useState(false);
  const [fit, setFit] = useState<number | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const more = useRef<HTMLButtonElement>(null);
  const reveal = useRef<number | null>(null);
  const list = chips.map((c) => c.key).join("|");

  useLayoutEffect(() => setFit(null), [list]);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    let width = el.clientWidth;
    const ro = new ResizeObserver(() => el.clientWidth !== width && ((width = el.clientWidth), setFit(null)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  useLayoutEffect(() => {
    const el = box.current;
    if (fit !== null || !el) return;
    const items = [...el.querySelectorAll<HTMLElement>(":scope > [data-chip]")];
    if (!items.length) return setFit(0);
    const onLine = items.findIndex((c) => c.offsetTop !== items[0].offsetTop);
    if (onLine === -1) return setFit(chips.length);
    const left = el.getBoundingClientRect().left;
    const room = el.clientWidth - (more.current?.offsetWidth ?? 0) - (parseFloat(getComputedStyle(el).columnGap) || 0);
    let n = onLine;
    while (n > 1 && items[n - 1].getBoundingClientRect().right - left > room) n--;
    setFit(n);
  }, [fit, list, chips.length]);
  useLayoutEffect(() => {
    if (reveal.current == null) return;
    box.current?.querySelectorAll<HTMLElement>(":scope > [data-chip]")[reveal.current]?.focus();
    reveal.current = null;
  }, [open]);

  const folds = fit !== null && fit < chips.length;
  const shown = fit === null || open || !folds ? chips : chips.filter((c, i) => i < fit || c.on);
  return (
    <div className="srcf-chiprow" role="group" aria-label={label}>
      <div className="srcf-chiprow-head"><span className="srcf-chiprow-label">{label}</span></div>
      <div className="srcf-chips" ref={box} data-one-line={!open || undefined}>
        {shown.map((c) => (
          <Chip key={c.key} variant="choice" pressed={c.on} onClick={c.pick} data-chip>
            {c.label}
            {c.count != null && <span className="srcf-count tabular">{c.count}</span>}
          </Chip>
        ))}
        {(fit === null || folds) && (
          <Chip ref={more} variant="choice" className="srcf-more" aria-expanded={open} onClick={() => (!open && (reveal.current = shown.length), setOpen((o) => !o))}>
            {open ? "Show Less" : `+${chips.length - shown.length || chips.length} More`}
          </Chip>
        )}
      </div>
    </div>
  );
}

const FOLD_ROWS = 3;
const SEARCH_FROM = 10;

function ChipRow({ label, chips, collapsible = false }: SourceFilterSection & { collapsible?: boolean }) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [folds, setFolds] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const q = query.trim().toLowerCase();
  const shown = q ? chips.filter((c) => c.on || c.label.toLowerCase().includes(q)) : chips;

  useLayoutEffect(() => {
    const el = box.current;
    if (!collapsible || !el) return;
    let raf = 0;
    const measure = () => {
      const first = el.firstElementChild as HTMLElement | null;
      if (!first) return setFolds(false);
      // Read all layout metrics before mutating inline styles (zero forced synchronous layout).
      const gap = parseFloat(getComputedStyle(el).rowGap) || 0;
      const max = FOLD_ROWS * first.offsetHeight + (FOLD_ROWS - 1) * gap;
      const over = el.scrollHeight > max + 1;
      el.style.setProperty("--fold-height", `${max}px`);
      setFolds(over);
    };
    measure();
    const ro = new ResizeObserver(() => {
      if (raf) return;
      raf = requestAnimationFrame(() => {
        raf = 0;
        measure();
      });
    });
    ro.observe(el);
    return () => {
      if (raf) cancelAnimationFrame(raf);
      ro.disconnect();
    };
  }, [collapsible, shown.length]);

  return (
    <div className="srcf-chiprow" role="group" aria-label={label}>
      <div className="srcf-chiprow-head">
        <span className="srcf-chiprow-label">{label}</span>
        {collapsible && chips.length > SEARCH_FROM &&
          (searching || q ? (
            <SearchField look="mini" className="srcf-chiprow-search" value={query} onChange={setQuery} onBlur={() => !query.trim() && setSearching(false)} label={`Search ${label.toLowerCase()}`} placeholder="Search" autoFocus />
          ) : (
            <IconButton className="srcf-chiprow-search-open" label={`Search ${label.toLowerCase()}`} onClick={() => setSearching(true)}><Search size={17} /></IconButton>
          ))}
      </div>
      <div className="srcf-chips" ref={box} data-folded={(folds && !open && !q) || undefined}>
        {shown.map((c) => (
          <Chip key={c.key} variant="choice" pressed={c.on} onClick={c.pick}>
            {c.label}
            {c.count != null && <span className="srcf-count tabular">{c.count}</span>}
          </Chip>
        ))}
      </div>
      {q && !shown.length && <p className="srcf-chiprow-empty">Nothing matches “{query.trim()}”.</p>}
      {folds && !q && (
        <button className="srcf-chiprow-more" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          {open ? "Show less" : `Show all ${chips.length}`}
        </button>
      )}
    </div>
  );
}
