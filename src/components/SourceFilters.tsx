import { memo, useCallback, useLayoutEffect, useMemo, useRef, useState } from "react";
import { SORTS, type SourceFilters } from "../lib/playback";
import type { SourceSort } from "../lib/types";
import { Close, Filters, Search } from "./icons";
import { IconButton } from "./ui/Button";
import { Segmented } from "./Segmented";
import { Dropdown } from "./Dropdown";
import { Chip } from "./ui/Chip";
import { PopoverPopup, PopoverRoot, PopoverTrigger } from "./ui/Popover";
import { SearchField } from "./ui/SearchField";

/**
 * The controls over a source list (see lib/playback/sources.ts). One decision is in
 * view, the one everybody makes - which picture - and the rest waits behind
 * a single button:
 *
 *   [ All | 4K | 1080p | 720p ]                      [⚙ Filters 2]
 *   Dolby Vision ✕   English ✕                          Clear All
 *
 * The popover holds sort, add-on, audio, source, size and the feature tags as rows of
 * chips. Whatever is narrowing the list (including tags Settings switched on
 * by themselves) shows under the bar, each one a tap away from gone.
 *
 * TV mode gets every choice as rows of chips, which a remote can reach.
 */
export const SourceFilterBar = memo(function SourceFilterBar({ f, tv = false, note }: { f: SourceFilters; tv?: boolean; note?: string }) {
  if (!f.total) return null;
  return tv ? <TvBar f={f} note={note} /> : <DesktopBar f={f} note={note} />;
});

/** Size steps, for the popover and the remote alike. */
const SIZE_PRESETS: { label: string; range: [number, number] | null }[] = [
  { label: "Any size", range: null },
  { label: "Under 2 GB", range: [0, 2] },
  { label: "2–8 GB", range: [2, 8] },
  { label: "8–20 GB", range: [8, 20] },
  { label: "Over 20 GB", range: [20, 10_000] },
];
const sameRange = (a: [number, number] | null, b: [number, number] | null) => a?.[0] === b?.[0] && a?.[1] === b?.[1];
const sizeLabel = (r: [number, number] | null) =>
  SIZE_PRESETS.find((p) => sameRange(p.range, r))?.label ?? (r ? `${r[0]}–${r[1]} GB` : "Any size");

export interface SourceFilterChip {
  key: string;
  label: string;
  count?: number;
  on: boolean;
  pick: () => void;
}
export interface SourceFilterSection {
  label: string;
  chips: SourceFilterChip[];
}

/** Every choice as a labelled row of chips. Quality is left out where the segmented control has it. */
/** `withQuality`: TV, where everything is chip rows; desktop has its own quality and add-on controls. */
export function sourceFilterSections(f: SourceFilters, withQuality: boolean): SourceFilterSection[] {
  const { filter, facets } = f;
  const out: SourceFilterSection[] = [
    {
      label: "Sort",
      chips: (Object.keys(SORTS) as SourceSort[]).map((k) => ({ key: k, label: SORTS[k], on: f.sort === k, pick: () => f.setSort(k) })),
    },
  ];
  if (withQuality && facets.res.length > 1)
    out.push({
      label: "Quality",
      chips: [
        { key: "", label: "Any", on: !filter.res, pick: () => f.set({ res: null }) },
        ...facets.res.map((r) => ({
          key: r.key,
          label: r.key === f.screenRes ? `${r.label} ★` : r.label,
          count: r.count,
          on: filter.res === r.key,
          pick: () => f.set({ res: filter.res === r.key ? null : r.key }),
        })),
      ],
    });
  if (withQuality && facets.addons.length > 1)
    out.push({
      label: "Add-on",
      chips: [
        { key: "", label: "All", on: !filter.addon, pick: () => f.set({ addon: null }) },
        ...facets.addons.map((a) => ({ key: a.key, label: a.label, count: a.count, on: filter.addon === a.key, pick: () => f.set({ addon: filter.addon === a.key ? null : a.key }) })),
      ],
    });
  if (facets.langs.length > 1)
    out.push({
      label: "Audio",
      chips: [
        { key: "", label: "Any", on: !filter.lang, pick: () => f.set({ lang: null }) },
        ...facets.langs.map((l) => ({ key: l.key, label: l.label, count: l.count, on: filter.lang === l.key, pick: () => f.set({ lang: filter.lang === l.key ? null : l.key }) })),
      ],
    });
  if (facets.sources.length > 1)
    out.push({
      label: "Source",
      chips: [
        { key: "", label: "Any", on: !filter.source, pick: () => f.set({ source: null }) },
        ...facets.sources.map((x) => ({ key: x.key, label: x.label, count: x.count, on: filter.source === x.key, pick: () => f.set({ source: filter.source === x.key ? null : x.key }) })),
      ],
    });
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
      chips: facets.tags.map((t) => ({
        key: t.key,
        label: t.label,
        count: filter.tags.includes(t.key) ? undefined : t.count,
        on: filter.tags.includes(t.key),
        pick: () => f.toggleTag(t.key),
      })),
    });
  return out;
}

/** What narrows the list besides the picture, each with its own undo. */
export function activeSourceFilters(f: SourceFilters) {
  const { filter, facets } = f;
  const out: { key: string; label: string; clear: () => void }[] = [];
  if (filter.lang)
    out.push({ key: "lang", label: facets.langs.find((l) => l.key === filter.lang)?.label ?? filter.lang, clear: () => f.set({ lang: null }) });
  if (filter.source) out.push({ key: "source", label: filter.source, clear: () => f.set({ source: null }) });
  if (filter.size) out.push({ key: "size", label: sizeLabel(filter.size), clear: () => f.set({ size: null }) });
  for (const t of filter.tags)
    out.push({ key: `tag:${t}`, label: facets.tags.find((x) => x.key === t)?.label ?? t, clear: () => f.toggleTag(t) });
  return out;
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
  const setRes = useCallback((v: string) => f.set({ res: v === "all" ? null : (v as typeof filter.res) }), [f]);
  const setAddon = useCallback((v: string) => f.set({ addon: v || null }), [f]);
  const clearActive = useCallback(() => f.set({ lang: null, size: null, source: null, tags: [] }), [f]);

  // On a phone Filters is its glyph alone, right after the picture choice (sheet.css).
  const filters = (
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
  );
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
        {filters}
      </div>
      {active.length > 0 && (
        <div className="srcf-active" role="group" aria-label="Filters on">
          {active.map((a) => (
            <Chip key={a.key} variant="tag" pressed onClick={a.clear} aria-label={`Remove ${a.label}`}>
              {a.label}
              <Close size={12} />
            </Chip>
          ))}
          <button className="srcf-clear" onClick={clearActive}>
            Clear All
          </button>
        </div>
      )}
    </div>
  );
}

function TvBar({ f, note }: { f: SourceFilters; note?: string }) {
  // Sort goes last on TV, under the filters it orders.
  const [sort, ...rest] = sourceFilterSections(f, true);
  return (
    <div className="srcf srcf-tv" data-nav-memory data-nav-group>
      {[...rest, sort].map((s) => (
        <TvChipRow key={s.label} {...s} />
      ))}
      {note && <p className="srcf-tv-note t-caption">{note}</p>}
    </div>
  );
}

/**
 * TV: one choice as a single line of chips. What doesn't fit on the line waits behind a "+N More" chip at its end,
 * so the panel shows every choice at a glance instead of a wall of audio languages and release names; More
 * opens the rest in place (and Show Less folds it again). A chip that's on is never folded away.
 */
function TvChipRow({ label, chips }: SourceFilterSection) {
  const [open, setOpen] = useState(false);
  // How many chips fit on the line with the More chip after them; null while measuring (everything drawn).
  const [fit, setFit] = useState<number | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const more = useRef<HTMLButtonElement>(null);
  const reveal = useRef<number | null>(null);
  const list = chips.map((c) => c.key).join("|");

  // Measured, since chip widths vary: drawn whole, then cut to the line. Again when the panel's width changes.
  useLayoutEffect(() => setFit(null), [list]);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    // Width only: folding changes the height, which mustn't start another measure.
    let width = el.clientWidth;
    const ro = new ResizeObserver(() => {
      if (el.clientWidth === width) return;
      width = el.clientWidth;
      setFit(null);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  useLayoutEffect(() => {
    const el = box.current;
    if (fit !== null || !el) return;
    const items = [...el.querySelectorAll<HTMLElement>(":scope > [data-chip]")];
    if (!items.length) return setFit(0);
    const top = items[0].offsetTop;
    const onLine = items.findIndex((c) => c.offsetTop !== top);
    if (onLine === -1) return setFit(chips.length);
    // Right edges from the chips' own box (offsetLeft would count from an ancestor, label column and all).
    const left = el.getBoundingClientRect().left;
    const gap = parseFloat(getComputedStyle(el).columnGap) || 0;
    const room = el.clientWidth - (more.current?.offsetWidth ?? 0) - gap;
    let n = onLine;
    while (n > 1 && items[n - 1].getBoundingClientRect().right - left > room) n--;
    setFit(n);
  }, [fit, list, chips.length]);

  // After More, the first chip it brought in takes the focus, so the remote carries on where it was.
  useLayoutEffect(() => {
    if (reveal.current == null) return;
    box.current?.querySelectorAll<HTMLElement>(":scope > [data-chip]")[reveal.current]?.focus();
    reveal.current = null;
  }, [open]);

  const folds = fit !== null && fit < chips.length;
  const shown = fit === null || open || !folds ? chips : chips.filter((c, i) => i < fit || c.on);
  const hidden = chips.length - shown.length;
  return (
    <div className="srcf-chiprow" role="group" aria-label={label}>
      <div className="srcf-chiprow-head">
        <span className="srcf-chiprow-label">{label}</span>
      </div>
      <div className="srcf-chips" ref={box} data-one-line={!open || undefined}>
        {shown.map((c) => (
          <Chip key={c.key} variant="choice" pressed={c.on} onClick={c.pick} data-chip>
            {c.label}
            {c.count != null && <span className="srcf-count tabular">{c.count}</span>}
          </Chip>
        ))}
        {(fit === null || folds) && (
          <Chip
            ref={more}
            variant="choice"
            className="srcf-more"
            aria-expanded={open}
            onClick={() => {
              if (!open) reveal.current = shown.length;
              setOpen((o) => !o);
            }}
          >
            {open ? "Show Less" : `+${hidden || chips.length} More`}
          </Chip>
        )}
      </div>
    </div>
  );
}

/** Rows of chips a choice shows before folding the rest away (desktop popover). */
const FOLD_ROWS = 3;
/** More chips than this: a search beside the label. */
const SEARCH_FROM = 10;

/**
 * One choice as a labelled row of chips. `collapsible` (the desktop popover):
 * past three rows the rest fold behind "Show all", and long rows get a search
 * beside their label. TV keeps every chip in reach of the remote.
 */
function ChipRow({ label, chips, collapsible = false }: SourceFilterSection & { collapsible?: boolean }) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [folds, setFolds] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const q = query.trim().toLowerCase();
  // Searching keeps what's on in view, so it can still be switched off.
  const shown = q ? chips.filter((c) => c.on || c.label.toLowerCase().includes(q)) : chips;
  const searchable = collapsible && chips.length > SEARCH_FROM;

  // Whether the chips run past FOLD_ROWS rows: measured, since chip widths vary.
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

  const folded = folds && !open && !q;
  return (
    <div className="srcf-chiprow" role="group" aria-label={label}>
      <div className="srcf-chiprow-head">
        <span className="srcf-chiprow-label">{label}</span>
        {/* A search glyph that opens into the field when it's wanted, and folds back once left empty. */}
        {searchable &&
          (searching || q ? (
            <SearchField
              look="mini"
              className="srcf-chiprow-search"
              value={query}
              onChange={setQuery}
              onBlur={() => !query.trim() && setSearching(false)}
              label={`Search ${label.toLowerCase()}`}
              placeholder="Search"
              autoFocus
            />
          ) : (
            <IconButton className="srcf-chiprow-search-open" label={`Search ${label.toLowerCase()}`} onClick={() => setSearching(true)}>
              <Search size={17} />
            </IconButton>
          ))}
      </div>
      <div className="srcf-chips" ref={box} data-folded={folded || undefined}>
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
