import { AnimatePresence, animate, motion } from "motion/react";
import { useCallback, useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent, type RefObject } from "react";
import { createPortal } from "react-dom";
import { useT } from "../../lib/i18n";
import { useSettings } from "../../lib/net";
import { buildChannel } from "../../lib/platform";
import { closeSettings, PAGE_SECTIONS, prefsCustomized, resetPrefs, sectionOf, usePrefs, useSettingsOverlay, type PageId } from "../../lib/settings";
import type { SettingEntry } from "../../lib/settings/catalog";
import { dismissDepth, isTextField, prefersReducedMotion, project, useFormFactor } from "../../lib/ui";
import { useSmoothCorners } from "../../lib/ui/cornerSmoothing";
import { SettingsPageBody } from "../../screens/settings/SettingsPageBody";
import { Avatar } from "../Avatar";
import { ChevronRight, Reset, Search, SignOut } from "../icons";
import type { SettingsHead } from "../SettingsOverlay";
import { revealSetting, useSettingsShell } from "../shared/settingsShared";
import { SearchField } from "../ui/SearchField";
import { FamilyHeaderGlyph, FamilyResetTray, sampleVelocity } from "./FamilyTray";

const GROUPS: { headingKey?: "settings.title" | "settings.section.sources" | "settings.group.system"; pages: PageId[] }[] = [
  { headingKey: "settings.title", pages: ["playback", "subtitles", "appearance", "browsing", "anime", "notifications"] },
  { headingKey: "settings.section.sources", pages: ["sources", "marketplace", "addons", "services"] },
  { headingKey: "settings.group.system", pages: ["advanced", "about"] },
];
const PHONE_HIDDEN_PAGES = new Set<PageId>(["controls", "controller"]);
const PHONE_MOVED: Record<string, { page: PageId; section: string }> = { swipeGestures: { page: "playback", section: "controls" } };
const SMOOTH_CARDS = ".fms-list, .fms-results, .ft-account-hero, .settings-card";
const FAMILY_PUSH = { type: "spring" as const, stiffness: 560, damping: 44, mass: 0.85 };
const FAMILY_ENTER = { duration: 0.26, ease: [0.22, 1, 0.36, 1] as const };

export function PhoneFamilySettings({ embedded = false, onExit, onHead }: { embedded?: boolean; onExit?: () => void; onHead?: (head: SettingsHead) => void }) {
  const t = useT();
  const { open, page: requested, embedded: openedEmbedded, settingId } = useSettingsOverlay();
  const visible = embedded ? true : open && !openedEmbedded;
  const prefs = usePrefs();
  const { data: settingsData } = useSettings();
  const { touch } = useFormFactor();
  const reduced = prefersReducedMotion();

  const [view, setView] = useState<"list" | "page">("list");
  const [searchOpen, setSearchOpen] = useState(false);
  const [resetTrayOpen, setResetTrayOpen] = useState(false);
  const [animating, setAnimating] = useState(false);
  const [swiping, setSwiping] = useState(false);
  const [navDir, setNavDir] = useState<1 | -1>(1);
  const [below, setBelow] = useState(0);
  const animTimer = useRef<number | undefined>(undefined);
  const listLayerRef = useRef<HTMLDivElement>(null);
  const pageLayerRef = useRef<HTMLDivElement>(null);
  const sectionLayerRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const stackRef = useRef<HTMLDivElement>(null);

  const transform = useCallback(
    (list: SettingEntry[]) => list.map((e) => (PHONE_MOVED[e.id] && touch ? { ...e, page: PHONE_MOVED[e.id].page } : e)).filter((e) => !PHONE_HIDDEN_PAGES.has(e.page)),
    [touch],
  );
  const s = useSettingsShell({
    visible,
    requested,
    requestedSettingId: settingId,
    transform,
    onReset: (asked) => { setView(asked ? "page" : "list"); setSearchOpen(false); setResetTrayOpen(false); setAnimating(false); },
  });

  const markAnimating = (dir: 1 | -1) => {
    setNavDir(dir);
    window.clearTimeout(animTimer.current);
    setAnimating(true);
    animTimer.current = window.setTimeout(() => setAnimating(false), reduced ? 40 : 260);
  };
  useEffect(() => () => window.clearTimeout(animTimer.current), []);
  useSmoothCorners(stackRef, SMOOTH_CARDS, 24, 60, visible);
  useEffect(() => { if (visible) setBelow(dismissDepth()); }, [visible]);

  const depth = view === "list" ? 0 : s.section ? 2 : 1;
  const openPage = (id: PageId, inSection: string | null = null) => { markAnimating(1); s.setPage(id); s.setSectionId(inSection); setView("page"); s.setQuery(""); setSearchOpen(false); };
  const openSection = (id: string) => { markAnimating(1); s.setSectionId(id); };
  const popOne = () => {
    if (s.section) { markAnimating(-1); s.setSectionId(null); }
    else if (view === "page") { markAnimating(-1); setView("list"); }
    else if (searchOpen) { setSearchOpen(false); s.setQuery(""); }
    else (onExit ?? closeSettings)();
  };

  useEffect(() => {
    if (onHead) onHead(view === "page" ? { label: s.section?.label ?? s.current.label, back: popOne } : { label: t("settings.title"), back: () => (onExit ?? closeSettings)() });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [onHead, onExit, view, s.current.label, s.section, t]);

  useEffect(() => {
    if (!visible) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || dismissDepth() > below) return;
      const at = document.activeElement;
      if ((at && at !== document.body && !at.closest(".t3s")) || (isTextField(at) && "value" in at && at.value)) return;
      e.preventDefault();
      e.stopPropagation();
      popOne();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [visible, view, s.section, searchOpen, below, onExit]);

  useEffect(() => {
    if (!s.target) return;
    const root = s.section ? sectionLayerRef.current : pageLayerRef.current;
    if (!root) return;
    const frame = requestAnimationFrame(() => { revealSetting(root, s.target!.entry); s.setTarget(null); });
    return () => cancelAnimationFrame(frame);
  }, [s.target, s.page, s.sectionId, s.section]);

  const sectionFor = (entry: SettingEntry) =>
    PHONE_MOVED[entry.id]?.page === entry.page ? PAGE_SECTIONS[entry.page]?.find((sec) => sec.id === PHONE_MOVED[entry.id].section) : sectionOf(entry.page, entry.id);
  const pick = (entry: SettingEntry) => { openPage(entry.page, sectionFor(entry)?.id ?? null); s.setTarget({ entry }); };

  const swipe = useEdgeSwipeBack({
    enabled: depth > 0 && !reduced,
    topRef: depth === 2 ? sectionLayerRef : pageLayerRef,
    underRef: depth === 2 ? pageLayerRef : listLayerRef,
    onStart: () => setSwiping(true),
    onEnd: (committed) => { setSwiping(false); if (committed) popOne(); },
  });

  const onKeyDown = (e: ReactKeyboardEvent<HTMLElement>) => {
    if (e.key === "/" && !(e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement)) {
      e.preventDefault();
      setSearchOpen(true);
      requestAnimationFrame(() => searchInputRef.current?.focus());
    }
  };

  const activeLabel = view === "page" ? (s.section?.label ?? s.current.label) : t("settings.title");
  const schemeRaw = settingsData?.colorScheme ?? "dark";
  const schemeLabel = schemeRaw === "system" ? t("common.system") : schemeRaw === "light" ? t("settings.appearance.colorScheme.light") : t("settings.appearance.colorScheme.dark");
  const titleShift = reduced ? 0 : navDir * 24;

  const content = (
    <>
      {!embedded && (
        <header className={`fms-header${searchOpen && depth === 0 ? " is-searching" : ""}`}>
          {searchOpen && depth === 0 ? (
            <motion.div key="search-bar" className="fms-head-search" initial={reduced ? { opacity: 0 } : { opacity: 0, x: 14 }} animate={{ opacity: 1, x: 0 }} transition={{ duration: reduced ? 0.08 : 0.18, ease: [0.22, 1, 0.36, 1] }}>
              <SearchField ref={searchInputRef} look="plain" className="t3s-search fms-search" value={s.query} onChange={s.setQuery} label={t("settings.searchPlaceholder")} placeholder={t("settings.searchPlaceholder")} />
              <button type="button" className="fms-search-cancel" onClick={() => { setSearchOpen(false); s.setQuery(""); }}>{t("common.cancel")}</button>
            </motion.div>
          ) : (
            <>
              <button type="button" className="fms-head-btn" aria-label={depth > 0 ? t("common.back") : t("settings.shell.closeSettings")} onClick={popOne}>
                <FamilyHeaderGlyph kind={depth > 0 ? "back" : "close"} />
              </button>
              <div className="fms-head-title-wrap">
                <AnimatePresence mode="popLayout" initial={false} custom={titleShift}>
                  <motion.h2 key={activeLabel} className="fms-head-title" custom={titleShift} initial={reduced ? { opacity: 0 } : { opacity: 0, x: titleShift }} animate={{ opacity: 1, x: 0 }} exit={reduced ? { opacity: 0 } : { opacity: 0, x: -titleShift }} transition={{ duration: reduced ? 0.08 : 0.2, ease: [0.22, 1, 0.36, 1] }}>
                    {activeLabel}
                  </motion.h2>
                </AnimatePresence>
              </div>
              {depth === 0 ? (
                <button type="button" className="fms-head-btn" aria-label={t("settings.searchPlaceholder")} onClick={() => { setSearchOpen(true); requestAnimationFrame(() => searchInputRef.current?.focus()); }}><Search size={20} /></button>
              ) : (
                <span className="fms-head-spacer" aria-hidden />
              )}
            </>
          )}
        </header>
      )}

      <div className="fms-stack" ref={stackRef} {...swipe}>
        <motion.div ref={listLayerRef} className="fms-layer fms-layer-list" data-covered={(depth > 0 && !animating && !swiping) || undefined} aria-hidden={depth > 0 || undefined} animate={reduced ? { opacity: depth > 0 ? 0 : 1 } : { x: depth > 0 ? "-35%" : "0%", opacity: depth > 0 ? 0 : 1 }} transition={reduced ? { duration: 0.08 } : FAMILY_PUSH}>
          <div className="fms-scroll">
            {embedded && (
              <div className="fms-search-holder">
                <SearchField ref={searchInputRef} look="plain" className="t3s-search fms-search" value={s.query} onChange={s.setQuery} label={t("settings.searchPlaceholder")} placeholder={t("common.search")} />
              </div>
            )}
            {s.searching ? (
              s.results.length ? (
                <div className="fms-results" role="listbox" aria-label={t("settings.shell.matchingSettings")}>
                  {s.results.map((entry) => {
                    const p = s.pageOf(entry.page);
                    const sec = sectionFor(entry);
                    return (
                      <button key={entry.id} type="button" className="fms-result" onClick={() => pick(entry)}>
                        <p.icon size={26} className="fms-row-ico" />
                        <span className="fms-result-text">
                          <span className="fms-result-title">{entry.title}</span>
                          <span className="fms-result-path">{sec ? `${p.label} › ${sec.label}` : p.label}</span>
                        </span>
                        <ChevronRight size={16} className="fms-row-chev" aria-hidden />
                      </button>
                    );
                  })}
                </div>
              ) : (
                <p className="t3s-empty">{t("settings.shell.noMatch", { query: s.query.trim() })}</p>
              )
            ) : (
              <>
                {s.account.enabled && (
                  <div className="fms-hero-wrap">
                    {s.account.status === "guest" ? (
                      <button type="button" className="ft-account-hero" onClick={s.account.showSignIn}>
                        <span className="ft-account-hero-icon" aria-hidden><SignOut size={22} style={{ transform: "scaleX(-1)" }} /></span>
                        <span className="ft-account-hero-text"><span className="ft-account-hero-title">{t("account.signIn")}</span><span className="ft-account-hero-sub">{t("settings.shell.signInSyncSub")}</span></span>
                        <ChevronRight size={16} className="fms-row-chev" aria-hidden />
                      </button>
                    ) : s.account.profile ? (
                      <button type="button" className="ft-account-hero" onClick={() => openPage("account")}>
                        <Avatar id={s.account.profile.avatar} />
                        <span className="ft-account-hero-text"><span className="ft-account-hero-title">{s.account.profile.name}</span></span>
                        <ChevronRight size={16} className="fms-row-chev" aria-hidden />
                      </button>
                    ) : null}
                  </div>
                )}

                {GROUPS.map((g, gi) => {
                  const items = s.pages.filter((p) => g.pages.includes(p.id));
                  if (!items.length) return null;
                  const heading = g.headingKey ? t(g.headingKey) : undefined;
                  return (
                    <div className="fms-group" role="group" aria-label={heading} key={g.headingKey ?? gi}>
                      {heading && <h3 className="fms-eyebrow">{heading}</h3>}
                      <div className="fms-list">
                        {items.map((p) => (
                          <button key={p.id} type="button" className="fms-row" data-page={p.id} aria-label={p.label} onClick={() => openPage(p.id)}>
                            <p.icon size={26} className="fms-row-ico" />
                            <span className="fms-row-label">{p.label}</span>
                            {p.id === "appearance" && <span className="fms-row-val" aria-hidden>{schemeLabel}</span>}
                            <ChevronRight size={17} className="fms-row-chev" aria-hidden />
                          </button>
                        ))}
                      </div>
                    </div>
                  );
                })}

                {!s.account.enabled && buildChannel === "dev" && (
                  <div className="fms-group"><div className="fms-list">
                    <button type="button" className="fms-row" onClick={() => openPage("advanced")}>
                      <SignOut size={26} className="fms-row-ico" style={{ transform: "scaleX(-1)" }} />
                      <span className="fms-row-label">Connect a database</span>
                      <ChevronRight size={16} className="fms-row-chev" aria-hidden />
                    </button>
                  </div></div>
                )}

                {prefsCustomized(prefs) && (
                  <div className="fms-group"><div className="fms-list">
                    <button type="button" className="fms-row fms-row-danger" onClick={() => setResetTrayOpen(true)}>
                      <Reset size={26} className="fms-row-ico" /><span className="fms-row-label">{t("settings.shell.restoreTitle")}</span>
                    </button>
                  </div></div>
                )}
              </>
            )}
          </div>
        </motion.div>

        <PushedLayer show={view === "page"} layerKey={`page:${s.page}`} layerRef={pageLayerRef} reduced={reduced} hidden={depth > 1} covered={depth > 1 && !animating && !swiping} page={s.page} section={null} openSection={openSection} />
        <PushedLayer show={view === "page" && !!s.section} layerKey={s.section ? `sec:${s.page}/${s.section.id}` : ""} layerRef={sectionLayerRef} reduced={reduced} top page={s.page} section={s.section?.id ?? null} openSection={openSection} />
      </div>

      <FamilyResetTray open={resetTrayOpen} onClose={() => setResetTrayOpen(false)} onConfirmReset={() => resetPrefs()} />
    </>
  );

  if (embedded) return <div className="t3s fms-root" data-embedded="" role="region" aria-label={activeLabel} onKeyDown={onKeyDown}>{content}</div>;
  if (typeof document === "undefined") return null;

  return createPortal(
    <AnimatePresence>
      {visible && (
        <motion.div className="t3s fms-root fms-fullscreen" role="dialog" aria-modal="true" aria-label={activeLabel} initial={reduced ? { opacity: 0 } : { y: "-100%" }} animate={reduced ? { opacity: 1 } : { y: "0%" }} exit={reduced ? { opacity: 0 } : { y: "-100%" }} transition={reduced ? { duration: 0.1 } : FAMILY_ENTER} onKeyDown={onKeyDown}>
          {content}
        </motion.div>
      )}
    </AnimatePresence>,
    document.body,
  );
}

function PushedLayer({ show, layerKey, layerRef, reduced, top, hidden, covered, page, section, openSection }: {
  show: boolean; layerKey: string; layerRef: RefObject<HTMLDivElement | null>; reduced: boolean;
  top?: boolean; hidden?: boolean; covered?: boolean; page: PageId; section: string | null; openSection: (id: string) => void;
}) {
  return (
    <AnimatePresence initial={false}>
      {show && (
        <motion.div ref={layerRef} key={layerKey} className={`fms-layer fms-layer-pushed${top ? " fms-layer-top" : ""}`} data-covered={covered || undefined} aria-hidden={hidden || undefined} initial={reduced ? { opacity: 0 } : { x: "100%", opacity: 0.35 }} animate={reduced ? { opacity: hidden ? 0 : 1 } : { x: hidden ? "-35%" : "0%", opacity: hidden ? 0 : 1 }} exit={reduced ? { opacity: 0 } : { x: "100%", opacity: 0 }} transition={reduced ? { duration: 0.08 } : FAMILY_PUSH}>
          <div className="fms-scroll fms-page-scroll"><div className="t3s-page fms-page"><SettingsPageBody page={page} section={section} openSection={openSection} /></div></div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

const clearStyles = (...els: (HTMLElement | null)[]) => { for (const el of els) if (el) { el.style.transform = ""; el.style.opacity = ""; } };

function useEdgeSwipeBack({ enabled, topRef, underRef, onStart, onEnd }: {
  enabled: boolean; topRef: RefObject<HTMLDivElement | null>; underRef: RefObject<HTMLDivElement | null>; onStart: () => void; onEnd: (committed: boolean) => void;
}) {
  const drag = useRef<{ id: number; startX: number; startY: number; last: number; lastT: number; v: number; dx: number; locked: boolean } | null>(null);
  return {
    onPointerDownCapture: (e: PointerEvent<HTMLElement>) => {
      if (!enabled || drag.current || e.button !== 0 || (e.pointerType === "touch" && !e.isPrimary) || e.clientX > 34) return;
      drag.current = { id: e.pointerId, startX: e.clientX, startY: e.clientY, last: e.clientX, lastT: performance.now(), v: 0, dx: 0, locked: false };
    },
    onPointerMove: (e: PointerEvent<HTMLElement>) => {
      const d = drag.current;
      if (!d || e.pointerId !== d.id) return;
      const rawX = e.clientX - d.startX;
      const rawY = e.clientY - d.startY;
      if (!d.locked) {
        if (Math.abs(rawX) < 10 && Math.abs(rawY) < 10) return;
        if (rawX <= 0 || Math.abs(rawY) > Math.abs(rawX)) { drag.current = null; return; }
        d.locked = true;
        e.currentTarget.setPointerCapture(e.pointerId);
        onStart();
      }
      sampleVelocity(d, e.clientX);
      const w = e.currentTarget.offsetWidth || window.innerWidth || 390;
      d.dx = Math.max(0, Math.min(w, rawX));
      const p = d.dx / w;
      if (topRef.current) { topRef.current.style.transform = `translateX(${d.dx}px)`; topRef.current.style.opacity = String(Math.max(0.25, 1 - p * 0.75)); }
      if (underRef.current) { underRef.current.style.transform = `translateX(${-35 * (1 - p)}%)`; underRef.current.style.opacity = String(Math.min(1, p)); }
    },
    onPointerUp: (e: PointerEvent<HTMLElement>) => {
      const d = drag.current;
      if (!d || e.pointerId !== d.id) return;
      drag.current = null;
      if (!d.locked) return;
      const w = e.currentTarget.offsetWidth || window.innerWidth || 390;
      const vx = performance.now() - d.lastT > 80 ? 0 : d.v;
      const top = topRef.current, under = underRef.current;
      if (vx >= -100 && (d.dx > w * 0.35 || d.dx + project(vx, 0.992) > w * 0.45)) { clearStyles(top, under); onEnd(true); }
      else {
        if (top) void animate(top, { x: 0, opacity: 1 }, { ...FAMILY_PUSH, velocity: vx }).finished.then(() => clearStyles(top));
        if (under) void animate(under, { x: "-35%", opacity: 0 }, FAMILY_PUSH).finished.then(() => clearStyles(under));
        onEnd(false);
      }
    },
    onPointerCancel: (e: PointerEvent<HTMLElement>) => {
      const d = drag.current;
      if (!d || e.pointerId !== d.id) return;
      drag.current = null;
      if (d.locked) { clearStyles(topRef.current, underRef.current); onEnd(false); }
    },
  };
}
