import { memo, useCallback, useEffect, useMemo, useRef, type CSSProperties, type ReactNode, type RefObject } from "react";
import { useT } from "../lib/i18n";
import { useNavigation } from "../lib/router";
import { openSettings } from "../lib/settings";
import { IconBell, IconDownload, IconSettings } from "./icons";
import { notifications } from "./store";
import { useArtTint, useTintSource, type TintSource } from "./tint";

/**
 * Isolated leaf for `.ph-head-bg`: subscribes to `tintSource` directly so 8-second carousel colour updates
 * touch only this single zero-children `<div>` without re-rendering the header or page tree.
 */
export const HeaderBg = memo(function HeaderBg({ tint, tintSource }: { tint?: CSSProperties; tintSource?: TintSource }) {
  const src = useTintSource(tintSource);
  const sourced = useArtTint(src);
  const style = useMemo<CSSProperties | undefined>(
    () => (tintSource ? (sourced ? ({ "--tint-dark": sourced.dark, "--tint-light": sourced.light } as CSSProperties) : undefined) : tint),
    [tintSource, sourced, tint],
  );
  return <div className="ph-head-bg" style={style} aria-hidden />;
});

/**
 * A tab's bar, pinned over its page: its name (or the profile, on My Polarity) on the left, Downloads and the
 * bell on the right, 52 pt under the status bar. At the top it's clear over the page; scrolled, it gets its
 * backing and the name eases down to 92% (Netflix's: 24.7 pt → 22.6 pt, measured), writing directly to leaf
 * elements on the compositor without recalculating the header subtree or rendering anything again.
 */
export const TabHeader = memo(function TabHeader({
  lead,
  children,
  scroller,
  actions = true,
  tint,
  tintSource,
  chips,
}: {
  lead?: ReactNode;
  children: ReactNode;
  scroller: RefObject<HTMLElement | null>;
  actions?: boolean;
  tint?: CSSProperties;
  tintSource?: TintSource;
  chips?: RefObject<HTMLElement | null>;
}) {
  const t = useT();
  const head = useRef<HTMLElement>(null);
  useCollapse(scroller, head, 56, chips);
  const { navigate } = useNavigation();
  const openDownloads = useCallback(() => navigate({ name: "library-collection", view: "downloads" }), [navigate]);
  const openNotifications = useCallback(() => notifications.set(true), []);
  const openPrefs = useCallback(() => openSettings(), []);
  return (
    <header className="ph-head" ref={head}>
      <HeaderBg tint={tint} tintSource={tintSource} />
      <div className="ph-head-row">
        <div className="ph-head-title">
          {lead}
          {children}
        </div>
        {actions && (
          <div className="ph-head-actions">
            <button type="button" className="ph-icon-btn" aria-label={t("nav.downloads")} onClick={openDownloads}>
              <IconDownload size={26} />
            </button>
            <button type="button" className="ph-icon-btn" aria-label={t("nav.notifications")} onClick={openNotifications}>
              <IconBell size={26} />
            </button>
            <button type="button" className="ph-icon-btn" aria-label={t("nav.settings")} onClick={openPrefs}>
              <IconSettings size={26} />
            </button>
          </div>
        )}
      </div>
    </header>
  );
});

export type CollapseWriter = (c: number) => void;

/**
 * Creates a leaf-element scroll collapse writer for a phone `.ph-head` / `.ph-sect-head` (or fallback `--c` for
 * desk `.dk-bar`), avoiding per-frame `querySelector` scans and inherited custom-property invalidation.
 */
export function createCollapseWriter(out: HTMLElement, scrollerEl?: HTMLElement | null, chipsRef?: RefObject<HTMLElement | null>): CollapseWriter {
  const isPhone = out.classList.contains("ph-head") || out.classList.contains("ph-sect-head");
  if (!isPhone) {
    return (c: number) => {
      out.style.setProperty("--c", c.toFixed(3));
      out.toggleAttribute("data-scrolled", c >= 1);
    };
  }
  const bg = out.querySelector<HTMLElement>(".ph-head-bg");
  const title = out.querySelector<HTMLElement>(".ph-head-title");
  const actions = out.querySelector<HTMLElement>(".ph-head-actions");
  const canHaveChips = !!chipsRef || !!scrollerEl?.parentElement?.classList.contains("ph-home");
  let cachedChips: HTMLElement | null = chipsRef?.current ?? (canHaveChips && scrollerEl ? scrollerEl.querySelector<HTMLElement>(".ph-chips") : null);
  let lastVisible = false;
  let lastScrolled = false;

  return (c: number) => {
    const visible = c > 0;
    const scrolled = c >= 1;
    if (bg) {
      bg.style.opacity = c === 0 ? "0" : c === 1 ? "1" : c.toFixed(3);
      if (visible !== lastVisible) {
        lastVisible = visible;
        bg.toggleAttribute("data-visible", visible);
      }
    }
    if (scrolled !== lastScrolled) {
      lastScrolled = scrolled;
      out.toggleAttribute("data-scrolled", scrolled);
    }
    const scale = c === 0 ? "" : `scale(${(1 - 0.08 * c).toFixed(4)})`;
    if (title) title.style.transform = scale;
    if (actions) actions.style.transform = scale;
    if (canHaveChips) {
      const chips = chipsRef?.current ?? (cachedChips?.isConnected ? cachedChips : (cachedChips = scrollerEl?.querySelector<HTMLElement>(".ph-chips") ?? null));
      if (chips) chips.style.opacity = c === 0 ? "" : Math.max(0, 1 - c * 1.6).toFixed(3);
    }
  };
}

/** Smoothly collapses `target` (and `.ph-chips` when present on Home) over the first `span` px of scroll. */
export function useCollapse(scroller: RefObject<HTMLElement | null>, target: RefObject<HTMLElement | null>, span: number, chipsRef?: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const el = scroller.current;
    const out = target.current;
    if (!el || !out) return;
    const write = createCollapseWriter(out, el, chipsRef);
    let frame = 0;
    let last = -1;
    const apply = () => {
      frame = 0;
      const c = Math.min(1, Math.max(0, el.scrollTop / span));
      if (c === last) return;
      last = c;
      write(c);
    };
    const onScroll = () => {
      if (!frame) frame = requestAnimationFrame(apply);
    };
    apply();
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      el.removeEventListener("scroll", onScroll);
      cancelAnimationFrame(frame);
    };
  }, [scroller, target, span, chipsRef]);
}
