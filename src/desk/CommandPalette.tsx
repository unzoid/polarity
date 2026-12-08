import "./commandPalette.css";
import {
  Bookmark,
  Calendar,
  CheckCircle2,
  Download,
  EyeOff,
  FastForward,
  Film,
  Flame,
  FolderOpen,
  Home,
  Keyboard,
  ListVideo,
  Monitor,
  Play,
  Search,
  Settings,
  Shuffle,
  Sparkles,
  SunMoon,
  Tv,
  X,
  type LucideIcon,
} from "lucide-react";
import {
  Fragment,
  memo,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from "react";
import {
  buildPaletteCommands,
  nextColorScheme,
  nextReduceMotion,
  nextScope,
  openAppShortcuts,
  PALETTE_SCOPES,
  queryPaletteCommands,
  readRecentCommands,
  recordRecentCommand,
  type CommandIcon,
  type CommandItem,
  type PaletteScope,
} from "../lib/commands/palette";
import { localStream, useDownloads, usePlaylists } from "../lib/library";
import { useT } from "../lib/i18n";
import { closePickForMe, openPickForMe } from "../lib/library/picker";
import { canOpenFiles, setOpenFilesOpen } from "../lib/localFiles";
import { useContinueWatching, useLibrary, useSettings, useUpdateSettings } from "../lib/net";
import { consumeNextQueuedItem, queueItemToPreview, usePlayQueue } from "../lib/playback/playQueue";
import { useRouter } from "../lib/router";
import { comboLabel, openSettings, setPrefs, useBindings, usePrefs } from "../lib/settings";
import { useLayer } from "../lib/ui";
import { setTvMode, tvModeAvailable } from "../tv/tvMode";
import type { HomeView } from "./DeskHome";
import { closeWatchStats } from "./WatchStatsSheet";

const ICONS: Record<CommandIcon, LucideIcon> = {
  play: Play,
  film: Film,
  tv: Tv,
  home: Home,
  anime: Flame,
  library: Bookmark,
  download: Download,
  calendar: Calendar,
  search: Search,
  tvMode: Monitor,
  playlist: ListVideo,
  settings: Settings,
  theme: SunMoon,
  eyeOff: EyeOff,
  check: CheckCircle2,
  fastForward: FastForward,
  sparkles: Sparkles,
  folder: FolderOpen,
  shuffle: Shuffle,
  keyboard: Keyboard,
};

function HighlightedTitle({ title, matches }: { title: string; matches: readonly number[] }) {
  if (!matches.length) return <>{title}</>;
  const matchSet = new Set(matches);
  const parts: ReactNode[] = [];
  let i = 0;
  while (i < title.length) {
    const matched = matchSet.has(i);
    let j = i + 1;
    while (j < title.length && matchSet.has(j) === matched) j++;
    const slice = title.slice(i, j);
    parts.push(matched ? <mark key={i} className="dk-cmd-mark">{slice}</mark> : <Fragment key={i}>{slice}</Fragment>);
    i = j;
  }
  return <>{parts}</>;
}

function CommandLeading({ item }: { item: CommandItem }) {
  const [imgFailed, setImgFailed] = useState(false);
  const Icon = ICONS[item.icon];
  if (item.poster && !imgFailed) {
    return (
      <span className="dk-cmd-leading" data-poster aria-hidden>
        <img
          className="dk-cmd-poster"
          src={item.poster}
          alt=""
          loading="lazy"
          decoding="async"
          onError={() => setImgFailed(true)}
        />
      </span>
    );
  }
  return (
    <span className="dk-cmd-leading" aria-hidden>
      <Icon size={15} strokeWidth={1.85} />
    </span>
  );
}

export interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  onHomeView: (view: HomeView) => void;
  onSearch: () => void;
  onShortcuts?: () => void;
}

export const CommandPalette = memo(function CommandPalette({
  open,
  onClose,
  onHomeView,
  onSearch,
  onShortcuts,
}: CommandPaletteProps) {
  const panelRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  // Register layer first so opener focus is captured BEFORE we focus the palette input.
  useLayer(panelRef, open, onClose, { modal: true });

  useEffect(() => {
    if (!open) return;
    inputRef.current?.focus({ preventScroll: true });
  }, [open]);

  if (!open) return null;

  return (
    <CommandPaletteContent
      panelRef={panelRef}
      inputRef={inputRef}
      onClose={onClose}
      onHomeView={onHomeView}
      onSearch={onSearch}
      onShortcuts={onShortcuts}
    />
  );
});

function CommandPaletteContent({
  panelRef,
  inputRef,
  onClose,
  onHomeView,
  onSearch,
  onShortcuts,
}: {
  panelRef: React.RefObject<HTMLDivElement | null>;
  inputRef: React.RefObject<HTMLInputElement | null>;
  onClose: () => void;
  onHomeView: (view: HomeView) => void;
  onSearch: () => void;
  onShortcuts?: () => void;
}) {
  const t = useT();
  const { stack, navigate, tab, backTo } = useRouter();
  const { data: continueWatching } = useContinueWatching();
  const { data: library } = useLibrary();
  const playlists = usePlaylists();
  const { data: downloads } = useDownloads();
  const playQueue = usePlayQueue();
  const { data: settings } = useSettings();
  const updateSettings = useUpdateSettings();
  const prefs = usePrefs();
  const bindings = useBindings();

  const [query, setQuery] = useState("");
  const [scope, setScope] = useState<PaletteScope>("all");
  const [activeIndex, setActiveIndex] = useState(0);
  const [recentIds, setRecentIds] = useState<string[]>(() => readRecentCommands());

  const listRef = useRef<HTMLDivElement>(null);
  const lastPointerRef = useRef<{ x: number; y: number } | null>(null);
  const navModeRef = useRef<"keyboard" | "pointer">("keyboard");

  const shortcuts = useMemo(
    () => ({
      search: bindings.search[0] ? comboLabel(bindings.search[0]) : undefined,
      toggleTv: bindings.toggleTv[0] ? comboLabel(bindings.toggleTv[0]) : undefined,
      openFile: bindings.openFile[0] ? comboLabel(bindings.openFile[0]) : undefined,
    }),
    [bindings.search, bindings.toggleTv, bindings.openFile, t],
  );

  const commands = useMemo(
    () =>
      buildPaletteCommands({
        continueWatching,
        library,
        playlists,
        downloads,
        playQueue,
        settings,
        prefs,
        tvModeAvailable,
        canOpenFiles,
        shortcuts,
      }),
    [continueWatching, library, playlists, downloads, playQueue, settings, prefs, shortcuts, t],
  );

  const { flat, sections } = useMemo(
    () => queryPaletteCommands(commands, query, scope, recentIds),
    [commands, query, scope, recentIds, t],
  );

  const safeIndex = flat.length > 0 ? Math.min(activeIndex, flat.length - 1) : -1;

  // Keep active item visible when navigating via keyboard.
  useEffect(() => {
    if (safeIndex < 0 || navModeRef.current !== "keyboard") return;
    const node = listRef.current?.querySelector<HTMLElement>(`[data-cmd-index="${safeIndex}"]`);
    node?.scrollIntoView({ block: "nearest" });
  }, [safeIndex, query, scope]);

  const root = stack[0];

  const execute = useCallback(
    (item: CommandItem) => {
      setRecentIds(recordRecentCommand(item.id));
      const p = item.payload;
      onClose();
      closeWatchStats();
      closePickForMe();
      switch (p.kind) {
        case "resume":
          navigate({ name: "player", type: p.type, metaId: p.metaId, videoId: p.videoId });
          break;
        case "detail":
          navigate({ name: "detail", type: p.type, id: p.id, preview: p.preview });
          break;
        case "playlist":
          navigate({ name: "playlist", id: p.id });
          break;
        case "playDownload":
          navigate({
            name: "player",
            type: p.download.type,
            metaId: p.download.metaId,
            videoId: p.download.id,
            stream: localStream(p.download),
          });
          break;
        case "navHome":
          onHomeView(p.view === "all" ? { kind: "all" } : { kind: "type", type: p.view });
          if (root.route.name !== "home") tab({ name: "home" });
          else if (stack.length > 1) backTo(root.key);
          break;
        case "navTab":
          if (p.tab === "search") {
            if (stack.length > 1) backTo(root.key);
            onSearch();
          } else if (root.route.name === p.tab) {
            if (stack.length > 1) backTo(root.key);
          } else {
            tab({ name: p.tab });
          }
          break;
        case "navDownloads":
          navigate({ name: "library-collection", view: "downloads" });
          break;
        case "tvMode":
          setTvMode(true);
          break;
        case "openSettings":
          openSettings(p.page, p.settingId ? { settingId: p.settingId } : undefined);
          break;
        case "cycleColorScheme":
          updateSettings.mutate({ colorScheme: nextColorScheme(settings?.colorScheme) });
          break;
        case "setColorScheme":
          updateSettings.mutate({ colorScheme: p.scheme });
          break;
        case "toggleBlurThumbs":
          updateSettings.mutate({ hideEpisodeThumbs: !settings?.hideEpisodeThumbs });
          break;
        case "toggleHideWatched":
          setPrefs({ hideWatched: !prefs.hideWatched });
          break;
        case "toggleSkipFiller":
          setPrefs({ animeSkipFiller: !prefs.animeSkipFiller });
          break;
        case "cycleReduceMotion":
          updateSettings.mutate({ reduceMotion: nextReduceMotion(settings?.reduceMotion) });
          break;
        case "openFile":
          setOpenFilesOpen(true);
          break;
        case "pickForMe":
          openPickForMe();
          break;
        case "openShortcuts":
          if (onShortcuts) onShortcuts();
          else openAppShortcuts();
          break;
        case "playQueue": {
          const first = consumeNextQueuedItem();
          if (!first) break;
          if (first.videoId || first.type === "movie") {
            navigate({ name: "player", type: first.type, metaId: first.metaId, videoId: first.videoId ?? first.metaId });
          } else {
            navigate({ name: "detail", type: first.type, id: first.metaId, preview: queueItemToPreview(first) });
          }
          break;
        }
      }
    },
    [backTo, navigate, onClose, onHomeView, onSearch, onShortcuts, prefs.animeSkipFiller, prefs.hideWatched, root, settings?.colorScheme, settings?.hideEpisodeThumbs, settings?.reduceMotion, stack.length, tab, updateSettings],
  );

  const handleKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
      return;
    }

    if (e.key === "Tab") {
      e.preventDefault();
      e.stopPropagation();
      navModeRef.current = "keyboard";
      setScope((cur) => nextScope(cur, e.shiftKey));
      setActiveIndex(0);
      return;
    }

    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (!flat.length) return;
      navModeRef.current = "keyboard";
      setActiveIndex((cur) => (cur + 1) % flat.length);
      return;
    }

    if (e.key === "ArrowUp") {
      e.preventDefault();
      if (!flat.length) return;
      navModeRef.current = "keyboard";
      setActiveIndex((cur) => (cur - 1 + flat.length) % flat.length);
      return;
    }

    if (e.key === "Enter" && !e.nativeEvent.isComposing) {
      if (safeIndex >= 0 && flat[safeIndex]) {
        e.preventDefault();
        execute(flat[safeIndex].item);
      }
    }
  };

  const handleItemPointerMove = (index: number, e: ReactPointerEvent<HTMLButtonElement>) => {
    const prev = lastPointerRef.current;
    if (!prev) {
      lastPointerRef.current = { x: e.clientX, y: e.clientY };
      return;
    }
    if (Math.abs(e.clientX - prev.x) <= 1 && Math.abs(e.clientY - prev.y) <= 1) return;
    lastPointerRef.current = { x: e.clientX, y: e.clientY };
    navModeRef.current = "pointer";
    if (activeIndex !== index) setActiveIndex(index);
  };

  const activeDescendant = safeIndex >= 0 ? `dk-cmd-opt-${safeIndex}` : undefined;

  return (
    <div
      className="dk-cmd-backdrop"
      onPointerDown={(e) => {
        if (e.target === e.currentTarget) {
          e.preventDefault();
          onClose();
        }
      }}
    >
      <div
        ref={panelRef}
        className="dk-cmd-panel"
        role="dialog"
        aria-modal="true"
        aria-label={t("nav.palette.title")}
        tabIndex={-1}
        onKeyDown={handleKeyDown}
      >
        <div className="dk-cmd-head">
          <Search size={17} strokeWidth={2} className="dk-cmd-search-icon" aria-hidden />
          <input
            ref={inputRef}
            className="dk-cmd-input"
            type="text"
            role="combobox"
            aria-expanded="true"
            aria-controls="dk-cmd-listbox"
            aria-activedescendant={activeDescendant}
            aria-autocomplete="list"
            aria-label={t("nav.palette.searchAria")}
            autoComplete="off"
            autoCorrect="off"
            spellCheck={false}
            placeholder={t("nav.palette.placeholder")}
            value={query}
            onChange={(e) => {
              navModeRef.current = "keyboard";
              setQuery(e.target.value);
              setActiveIndex(0);
            }}
          />
          {query ? (
            <button
              type="button"
              className="dk-cmd-clear"
              aria-label={t("nav.palette.clearSearch")}
              onPointerDown={(e) => e.preventDefault()}
              onClick={() => {
                setQuery("");
                setActiveIndex(0);
                inputRef.current?.focus();
              }}
            >
              <X size={14} strokeWidth={2} />
            </button>
          ) : (
            <kbd className="dk-cmd-kbd">Esc</kbd>
          )}
        </div>

        <div className="dk-cmd-scopes">
          <div className="dk-cmd-scope-list" role="tablist" aria-label={t("nav.palette.filterScope")}>
            {PALETTE_SCOPES.map((s) => (
              <button
                key={s.id}
                type="button"
                role="tab"
                className="dk-cmd-scope"
                aria-selected={scope === s.id}
                tabIndex={-1}
                onPointerDown={(e) => e.preventDefault()}
                onClick={() => {
                  navModeRef.current = "keyboard";
                  setScope(s.id);
                  setActiveIndex(0);
                  inputRef.current?.focus();
                }}
              >
                {s.label}
              </button>
            ))}
          </div>
        </div>

        <div
          ref={listRef}
          id="dk-cmd-listbox"
          className="dk-cmd-list"
          role="listbox"
          aria-label={t("nav.palette.commands")}
        >
          {sections.length > 0 ? (
            sections.map((section) => (
              <div key={section.id} className="dk-cmd-section" role="group" aria-label={section.label || t("nav.palette.results")}>
                {section.label && <p className="dk-cmd-section-title">{section.label}</p>}
                {section.items.map(({ entry, index }) => {
                  const selected = index === safeIndex;
                  const { item, matches } = entry;
                  return (
                    <button
                      key={`${section.id}:${item.id}`}
                      id={`dk-cmd-opt-${index}`}
                      type="button"
                      role="option"
                      aria-selected={selected}
                      tabIndex={-1}
                      data-cmd-index={index}
                      data-cmd-id={item.id}
                      className="dk-cmd-item"
                      onPointerDown={(e) => e.preventDefault()}
                      onPointerMove={(e) => handleItemPointerMove(index, e)}
                      onClick={() => execute(item)}
                    >
                      <CommandLeading item={item} />
                      <span className="dk-cmd-body">
                        <span className="dk-cmd-title">
                          <HighlightedTitle title={item.title} matches={matches} />
                        </span>
                        {item.subtitle && <span className="dk-cmd-subtitle">{item.subtitle}</span>}
                        {item.progress != null && (
                          <span className="dk-cmd-progress" aria-hidden>
                            <i style={{ width: `${Math.round(item.progress * 100)}%` }} />
                          </span>
                        )}
                      </span>
                      <span className="dk-cmd-trailing">
                        {item.meta && <span className="dk-cmd-meta tabular">{item.meta}</span>}
                        {item.badge && <span className="dk-cmd-badge">{item.badge}</span>}
                        {item.shortcut && item.shortcut.length > 0 ? (
                          <span className="dk-cmd-keys" aria-hidden>
                            {item.shortcut.map((k, ki) => (
                              <kbd key={ki} className="dk-cmd-kbd">{k}</kbd>
                            ))}
                          </span>
                        ) : (
                          selected && !item.badge && <kbd className="dk-cmd-kbd dk-cmd-enter" aria-hidden>↵</kbd>
                        )}
                      </span>
                    </button>
                  );
                })}
              </div>
            ))
          ) : (
            <div className="dk-cmd-empty">
              <p className="dk-cmd-empty-title">{t("nav.palette.emptyTitle")}</p>
              <p className="dk-cmd-empty-sub">
                {scope !== "all"
                  ? t("nav.palette.emptyScoped")
                  : t("nav.palette.emptyAll")}
              </p>
            </div>
          )}
        </div>

        <footer className="dk-cmd-foot" aria-hidden>
          <div className="dk-cmd-hints">
            <span className="dk-cmd-hint">
              <kbd className="dk-cmd-kbd">↑</kbd>
              <kbd className="dk-cmd-kbd">↓</kbd>
              <span>{t("nav.palette.hint.navigate")}</span>
            </span>
            <span className="dk-cmd-hint">
              <kbd className="dk-cmd-kbd">Tab</kbd>
              <span>{t("nav.palette.hint.scope")}</span>
            </span>
            <span className="dk-cmd-hint">
              <kbd className="dk-cmd-kbd">Esc</kbd>
              <span>{t("common.close")}</span>
            </span>
          </div>
          <span className="dk-cmd-count tabular">
            {t("nav.palette.resultCount", { count: flat.length })}
          </span>
        </footer>
      </div>
    </div>
  );
}
