import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import "../styles/sources-overlay.css";
import { Filters } from "../components/icons";
import { activeSourceFilters, sourceFilterSections, type SourceFilterSection } from "../components/SourceFilters";
import { sourcesEmptyInfo, StreamResultsBody, useSourcesController } from "../components/shared/sources";
import { useT } from "../lib/i18n";
import { openSettings, type PageId } from "../lib/settings";
import type { ContentType, RankedStream } from "../lib/types";
import { prefersReducedMotion, useLayer } from "../lib/ui";
import { IconCheck, IconChevronDown, IconClose } from "./icons";

const FILTER_FOLD = 10;
/** Matches sources-overlay.css `.ph-sources-overlay[data-leaving]` fade-out duration (105ms). */
const LEAVE_MS = 110;

type OverlayView = "list" | "addon" | "filters";

export function SourcesOverlay({
  open,
  onClose,
  title,
  subtitle,
  request,
  currentKey,
  onPick,
}: {
  open: boolean;
  onClose: () => void;
  title?: string;
  subtitle?: string;
  request: { type: ContentType; metaId?: string; videoId: string } | null;
  currentKey?: string;
  onPick: (s: RankedStream) => void;
}) {
  const t = useT();
  const heading = title ?? t("player.sources");
  const [shown, setShown] = useState(open);
  const [leaving, setLeaving] = useState(false);
  const [view, setView] = useState<OverlayView>("list");
  const panel = useRef<HTMLDivElement>(null);

  if (open && !shown) {
    setShown(true);
    if (leaving) setLeaving(false);
    if (view !== "list") setView("list");
  }

  useEffect(() => {
    if (open) {
      setShown(true);
      setLeaving(false);
      setView("list");
    } else if (shown) {
      if (prefersReducedMotion()) {
        setShown(false);
        setLeaving(false);
        return;
      }
      setLeaving(true);
      const t = window.setTimeout(() => {
        setShown(false);
        setLeaving(false);
      }, LEAVE_MS);
      return () => window.clearTimeout(t);
    }
  }, [open]); // eslint-disable-line react-hooks/exhaustive-deps

  const portalRoot = useMemo(() => (shown ? document.querySelector(".ph") ?? document.body : null), [shown]);

  // Escape / Android back / iOS edge swipe steps out of Add-on or Filters first, then closes the overlay.
  useLayer(panel, open && shown && !!request && !!portalRoot, () => (view !== "list" ? setView("list") : onClose()), { modal: true });

  if (!shown || !request || !portalRoot) return null;

  return createPortal(
    <div
      className="ph-sources-overlay scheme-dark"
      ref={panel}
      role="dialog"
      aria-modal
      aria-label={view === "addon" ? t("player.sources.sectionAddon") : view === "filters" ? t("player.sources.filters") : heading}
      data-view={view}
      data-leaving={leaving || undefined}
      tabIndex={-1}
    >
      <SourcesOverlayBody
        key={request.videoId}
        type={request.type}
        metaId={request.metaId}
        videoId={request.videoId}
        title={heading}
        subtitle={subtitle}
        currentKey={currentKey}
        view={view}
        setView={setView}
        onPick={onPick}
        onClose={onClose}
      />
    </div>,
    portalRoot,
  );
}

function SourcesOverlayBody({
  type,
  metaId,
  videoId,
  title,
  subtitle,
  currentKey,
  view,
  setView,
  onPick,
  onClose,
}: {
  type: ContentType;
  metaId?: string;
  videoId: string;
  title: string;
  subtitle?: string;
  currentKey?: string;
  view: OverlayView;
  setView: (v: OverlayView) => void;
  onPick: (s: RankedStream) => void;
  onClose: () => void;
}) {
  const t = useT();
  const scrollRef = useRef<HTMLDivElement>(null);
  const addonScrollRef = useRef<HTMLDivElement>(null);
  const ctrl = useSourcesController({ type, metaId, videoId, onPick, scrollRef, paginate: view === "list" });
  const { f, data, isLoading, hidden } = ctrl;
  const showSettings = (page: PageId) => (onClose(), openSettings(page));

  // Keep the selected add-on in view when opening the Add-on chooser.
  useEffect(() => {
    if (view === "addon") addonScrollRef.current?.querySelector<HTMLElement>("[aria-current='true']")?.scrollIntoView({ block: "center" });
  }, [view]);

  const active = activeSourceFilters(f);
  const hasSecondaryFilters = active.length > 0 || f.sort !== "best";
  const selectedAddon = f.filter.addon ? f.facets.addons.find((a) => a.key === f.filter.addon)?.label ?? f.filter.addon : null;

  if (view === "addon") {
    return (
      <>
        <header className="ph-src-head ph-src-subhead" key="addon-head">
          <h2 className="ph-src-title">{t("player.sources.sectionAddon")}</h2>
        </header>
        <div className="ph-src-scroll ph-src-picker" ref={addonScrollRef} key="addon-body">
          <ul className="ph-src-choices">
            <li>
              <button type="button" aria-current={!f.filter.addon} onClick={() => (f.set({ addon: null }), setView("list"))}>
                {t("player.sources.allAddons")}
              </button>
            </li>
            {f.facets.addons.map((a) => (
              <li key={a.key}>
                <button type="button" aria-current={f.filter.addon === a.key} onClick={() => (f.set({ addon: f.filter.addon === a.key ? null : a.key }), setView("list"))}>
                  <span>{a.label}</span>
                  <span className="ph-src-choice-count tabular">{a.count}</span>
                </button>
              </li>
            ))}
          </ul>
        </div>
        <button type="button" className="ph-list-close" aria-label={t("player.sources.backToSourcesAria")} onClick={() => setView("list")}>
          <IconClose size={28} stroke={2.2} />
        </button>
      </>
    );
  }

  if (view === "filters") {
    return (
      <>
        <header className="ph-src-head ph-src-subhead" key="filters-head">
          <h2 className="ph-src-title">{t("player.sources.filters")}</h2>
          <p className="ph-src-sub tabular">{f.matched === 0 ? t("player.sources.noMatching") : t("player.sources.matchingCount", { count: f.matched })}</p>
          {hasSecondaryFilters && (
            <button type="button" className="ph-src-reset" onClick={() => (f.set({ lang: null, size: null, source: null, tags: [] }), f.setSort("best"))}>
              {t("common.reset")}
            </button>
          )}
        </header>
        <div className="ph-src-scroll ph-src-filters-body" key="filters-body">
          <div className="ph-src-filter-sections">
            {sourceFilterSections(f, false).map((section) => (
              <OverlayFilterSection key={section.label} section={section} />
            ))}
            {hidden > 0 && <p className="ph-src-note">{t("player.sources.moreHiddenBySettings", { count: hidden })}</p>}
          </div>
        </div>
        <button type="button" className="ph-list-close" aria-label={t("common.done")} onClick={() => setView("list")}>
          <IconCheck size={28} stroke={2.2} />
        </button>
      </>
    );
  }

  const showQualities = f.total > 0 && f.facets.res.length > 1;
  const showAddon = f.total > 0 && f.facets.addons.length > 1;
  const empty = !isLoading ? sourcesEmptyInfo(ctrl, false, 16, showSettings) : null;

  return (
    <>
      <header className="ph-src-head" key="list-head">
        <h2 className="ph-src-title">{title}</h2>
        {subtitle && <p className="ph-src-sub">{subtitle}</p>}
        <div className="ph-src-controls-slot" data-shown={f.total > 0 || undefined} aria-hidden={f.total === 0 || undefined}>
          <div className="ph-src-controls-inner">
            {f.total > 0 && (
              <div className="ph-src-controls">
                {showQualities && (
                  <div className="ph-src-qualities" role="radiogroup" aria-label={t("player.sources.pictureQualityAria")}>
                    {[{ id: "all", label: t("player.sources.all") }, ...f.facets.res.map((r) => ({ id: r.key as string, label: r.key === "other" ? "SD" : r.label }))].map((opt) => (
                      <button
                        key={opt.id}
                        type="button"
                        role="radio"
                        aria-checked={(f.filter.res ?? "all") === opt.id}
                        className="ph-src-quality"
                        onClick={() => f.set({ res: opt.id === "all" ? null : (opt.id as typeof f.filter.res) })}
                      >
                        <span>{opt.label}</span>
                      </button>
                    ))}
                  </div>
                )}
                <div className="ph-src-bar" data-single={!showAddon || undefined}>
                  {showAddon && (
                    <button type="button" className="ph-src-pill ph-src-addon-btn" aria-label={t("player.sources.sectionAddon")} data-active={!!selectedAddon || undefined} onClick={() => setView("addon")}>
                      <span className="ph-src-pill-text">{selectedAddon ?? t("player.sources.allAddons")}</span>
                      <IconChevronDown size={13} stroke={2.2} />
                    </button>
                  )}
                  <button
                    type="button"
                    className="ph-src-pill ph-src-filters-btn"
                    aria-label={active.length ? t("player.sources.filtersActiveAria", { count: active.length }) : t("player.sources.filters")}
                    data-active={hasSecondaryFilters || undefined}
                    onClick={() => setView("filters")}
                  >
                    <Filters size={14} strokeWidth={2} />
                    <span>{t("player.sources.filters")}</span>
                    {active.length > 0 && <span className="ph-src-pill-count tabular">{active.length}</span>}
                  </button>
                </div>
                {active.length > 0 && (
                  <div className="ph-src-active" role="group" aria-label={t("player.sources.filtersOnAria")}>
                    {active.map((a) => (
                      <button key={a.key} type="button" className="ph-src-active-item" onClick={a.clear} aria-label={t("player.sources.removeFilterAria", { label: a.label })}>
                        <span>{a.label}</span>
                        <IconClose size={12} stroke={2.4} />
                      </button>
                    ))}
                    <button type="button" className="ph-src-active-clear" onClick={() => f.set({ lang: null, size: null, source: null, tags: [] })}>
                      {t("common.clear")}
                    </button>
                  </div>
                )}
              </div>
            )}
          </div>
        </div>
      </header>

      <div className="ph-src-scroll" ref={scrollRef} key="list-body">
        {isLoading ? (
          <div className="ph-src-loading" aria-busy="true" aria-label={t("player.sources.loadingAria")}>
            {[0, 1, 2, 3, 4].map((i) => (
              <div key={i} className="ph-src-sk" data-featured={i === 0 || undefined} aria-hidden>
                <span className="ph-src-sk-lead" />
                <span className="ph-src-sk-text">
                  <span className="ph-src-sk-title" style={{ width: i === 0 ? "46%" : i % 2 === 0 ? "38%" : "32%" }} />
                  <span className="ph-src-sk-sub" style={{ width: i === 0 ? "78%" : i % 2 === 0 ? "68%" : "58%" }} />
                </span>
                <span className="ph-src-sk-size" />
              </div>
            ))}
          </div>
        ) : empty ? (
          <div className="ph-src-empty">
            <p>{empty.message}</p>
            <div className="ph-src-empty-actions">
              {empty.actions.map((a) => (
                <button key={a.label} type="button" className={`ph-src-empty-btn${a.muted ? " ph-src-empty-muted" : ""}`} onClick={a.onClick}>
                  {a.icon}
                  <span>{a.label}</span>
                </button>
              ))}
            </div>
          </div>
        ) : !data ? null : (
          <div className="ph-src-list">
            <StreamResultsBody
              ctrl={ctrl}
              variant="overlay"
              currentKey={currentKey}
              kickerClass="ph-src-kicker"
              footerClass="ph-src-footer"
              statusClass="ph-src-status"
              noteClass="ph-src-note"
              emptyNoMatch={
                <div className="ph-src-empty">
                  <p>{t("player.sources.noFilterMatches")}</p>
                  <button type="button" className="ph-src-empty-btn" onClick={f.clear}>
                    <span>{t("player.sources.clearFilters")}</span>
                  </button>
                </div>
              }
              renderMore={(remaining, loadMore) => (
                <button type="button" onClick={loadMore}>
                  {t("player.sources.showMoreLeft", { count: remaining })}
                </button>
              )}
            />
          </div>
        )}
      </div>

      <button type="button" className="ph-list-close" aria-label={t("common.close")} onClick={onClose}>
        <IconClose size={28} stroke={2.2} />
      </button>
      {ctrl.info.panel}
    </>
  );
}

function OverlayFilterSection({ section }: { section: SourceFilterSection }) {
  const t = useT();
  const [expanded, setExpanded] = useState(false);
  const folds = section.chips.length > FILTER_FOLD;
  const shown = expanded || !folds ? section.chips : section.chips.filter((c, i) => i < FILTER_FOLD || c.on);
  return (
    <section className="ph-src-fsec" role="group" aria-label={section.label}>
      <h3 className="ph-src-kicker">{section.label}</h3>
      <div className="ph-src-fopts">
        {shown.map((c) => (
          <button key={c.key} type="button" className="ph-src-fopt" aria-pressed={c.on} onClick={c.pick}>
            <span>{c.label}</span>
            {c.count != null && <span className="ph-src-fcount tabular">{c.count}</span>}
          </button>
        ))}
      </div>
      {folds && (
        <button type="button" className="ph-src-fmore" aria-expanded={expanded} onClick={() => setExpanded((e) => !e)}>
          {expanded ? t("common.showLess") : t("player.sources.showAllCount", { count: section.chips.length })}
        </button>
      )}
    </section>
  );
}
