import { useEffect, useMemo, useRef, type CSSProperties, type ReactNode } from "react";
import { AnimeSearchPoster, SearchClearButton, useDeskSearchController, useSearchInputFocus } from "../components/shared/browseSearch";
import { Tip } from "../components/ui/Tooltip";
import {
  addRecentSearch, clearRecentSearches, searchMinLength, setSearchPhase, setSearchText,
  useBrowseFeatured, useFeatured, useRecentSearches, useSearchActivity, useSearchText,
} from "../lib/catalog";
import { useSettings } from "../lib/net";
import { usePrefs } from "../lib/settings";
import { accentSpectrum, resolveAccent } from "../lib/theme";
import { IconSearch } from "../phone/icons";
import { BarActions } from "./Bar";
import type { Chrome } from "./Nav";
import { Poster, PosterSkeletons } from "./Rows";

const VIBE_PROMPTS = [
  "comforting christmas movie", "cozy anime without fighting", "new jersey mob boss",
  "slow burn korean revenge thriller", "fun sci-fi movie not depressing", "old documentary with war",
] as const;

export function DeskSearch({ active, chrome }: { active: boolean; chrome: Chrome }) {
  const text = useSearchText();
  const activity = useSearchActivity();
  const { data: settings } = useSettings();
  const [sp1, sp2, sp3] = accentSpectrum(settings ? resolveAccent(settings) : "#5E5CE6");
  const spectrumStyle = { "--sp-1": sp1, "--sp-2": sp2, "--sp-3": sp3 } as CSSProperties;
  const input = useRef<HTMLInputElement>(null);
  useSearchInputFocus(active, input);
  const query = text.trim();
  const hasQuery = query.length >= searchMinLength(query);
  const phase = hasQuery ? activity.phase : "idle";

  useEffect(() => {
    if (!hasQuery) setSearchPhase("idle");
    return () => setSearchPhase("idle");
  }, [hasQuery]);

  return (
    <div className="dk-page dk-search">
      <div className="dk-search-aurora" data-phase={phase !== "idle" ? phase : undefined} style={spectrumStyle} aria-hidden />
      {chrome === "tabs" && (
        <header className="dk-bar dk-search-bar" data-tauri-drag-region>
          <label className="dk-field" data-phase={phase !== "idle" ? phase : undefined} style={spectrumStyle}>
            <span className="dk-search-beam" aria-hidden />
            {phase === "settled" && activity.doneSeq > 0 && <span key={activity.doneSeq} className="dk-search-done-ring" aria-hidden />}
            <IconSearch size={22} />
            <input
              ref={input}
              type="search"
              aria-label="Search"
              enterKeyHint="search"
              autoComplete="off"
              spellCheck={false}
              placeholder="Titles, vibes, or describe a plot…"
              value={text}
              onChange={(e) => setSearchText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && query) addRecentSearch(query);
                if (e.key === "Escape" && text) { e.preventDefault(); setSearchText(""); }
              }}
            />
            {text && <SearchClearButton className="dk-field-clear" stroke="var(--dk-field)" inputRef={input} />}
          </label>
          <BarActions />
        </header>
      )}
      <div className="dk-scroll">
        {hasQuery ? (
          <div key="results" className="dk-search-view"><Results text={query} /></div>
        ) : (
          <div key="discover" className="dk-search-discover dk-search-view"><DiscoverStart /></div>
        )}
      </div>
    </div>
  );
}

function PillSection({ className, title, action, items, icon }: { className: string; title: string; action?: ReactNode; items: readonly string[]; icon?: ReactNode }) {
  if (!items.length) return null;
  return (
    <section className={className}>
      <h2 className="dk-row-title"><span className="dk-row-name">{title}</span>{action}</h2>
      <div className="dk-recent-list">
        {items.map((q) => <button key={q} type="button" className="dk-search-pill" onClick={() => setSearchText(q)}>{icon}<span>{q}</span></button>)}
      </div>
    </section>
  );
}

function DiscoverStart() {
  const recent = useRecentSearches();
  const { animeEnabled } = usePrefs();
  const prompts = useMemo(() => (animeEnabled ? VIBE_PROMPTS : VIBE_PROMPTS.filter((p) => !p.includes("anime"))), [animeEnabled]);
  const items = useBrowseFeatured(useFeatured().data);
  const clock = (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
      <circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" />
    </svg>
  );
  return (
    <>
      <PillSection className="dk-recent" title="Recent Searches" items={recent.slice(0, 8)} icon={clock} action={<button type="button" className="dk-text-btn" onClick={clearRecentSearches}>Clear</button>} />
      <PillSection className="dk-vibe-prompts" title="Try Searching by Vibe" items={prompts} />
      <GridBlock title="Popular" as="section">
        {items ? items.slice(0, 21).map((m) => <Poster key={`${m.type}:${m.id}`} item={m} />) : <PosterSkeletons count={14} />}
      </GridBlock>
    </>
  );
}

function GridBlock({ title, busy, as: Tag = "div", children }: { title: string; busy?: boolean; as?: "div" | "section"; children: ReactNode }) {
  return (
    <Tag className="dk-grid-block">
      <h2 className="dk-row-title"><span className="dk-row-name">{title}</span></h2>
      <div className="dk-grid" aria-busy={busy || undefined}>{children}</div>
    </Tag>
  );
}

function Results({ text }: { text: string }) {
  const s = useDeskSearchController(text);
  const header = (
    <>
      {!s.pureFilterQuery && s.isFuzzyMode && s.correctedTitle && (
        <p className="dk-search-correction" role="status" aria-live="polite">
          <span>Showing results for </span>
          <button type="button" onClick={() => setSearchText(s.correctedTitle!)}>{s.correctedTitle}</button>
        </p>
      )}
      {s.activeChips.length > 0 && (
        <div className="dk-search-scopes" role="group" aria-label="Smart search filters">
          {s.activeChips.map((chip) => (
            <Tip key={chip.id} content={`Remove “${chip.label}” filter`} side="top">
              <button type="button" className="dk-search-pill" onClick={() => s.dismissChip(chip.id)}><span>{chip.label}</span><span aria-hidden>×</span></button>
            </Tip>
          ))}
        </div>
      )}
    </>
  );

  if (s.isError && !s.hasInstantResults) {
    return <>{header}<div className="dk-state"><p>Search isn't working right now.</p><button type="button" className="dk-btn dk-btn-glass" onClick={() => void s.refetch()}>Try Again</button></div></>;
  }
  if (!s.ready) return <>{header}<GridBlock title="Top Results" busy><PosterSkeletons count={14} /></GridBlock></>;
  if (!s.unifiedTop.length && !s.anime.loading && !s.smartLoading) {
    return (
      <>
        {header}
        <div className="dk-state">
          <h2>No matches for “{s.deferred}”</h2>
          <p>{s.activeChips.length ? "Click × on a filter chip above to broaden your search." : "Try a different title, mood, or plot description."}</p>
        </div>
      </>
    );
  }

  const scopeView: Record<typeof s.activeScope, ReactNode> = {
    all: s.unifiedTop.length > 0 && (
      <GridBlock title="Top Results">
        {s.unifiedTop.map((e) => (e.kind === "anime" ? <AnimeSearchPoster key={`anime:${e.id}`} prefix="dk" anime={e.anime} /> : <Poster key={e.id} item={e.item} />))}
      </GridBlock>
    ),
    series: s.series.length > 0 && <GridBlock title="Shows">{s.series.map((m) => <Poster key={`${m.type}:${m.id}`} item={m} />)}</GridBlock>,
    movie: s.movies.length > 0 && <GridBlock title="Movies">{s.movies.map((m) => <Poster key={`${m.type}:${m.id}`} item={m} />)}</GridBlock>,
    anime: <GridBlock title="Anime">{s.animeItems.length ? s.animeItems.map((a) => <AnimeSearchPoster key={a.id} prefix="dk" anime={a} />) : <PosterSkeletons count={7} />}</GridBlock>,
  };

  return (
    <div onClickCapture={(e) => (e.target as HTMLElement).closest(".dk-poster") && addRecentSearch(s.deferred)}>
      {header}
      {s.tabs.length > 2 && (
        <div className="dk-search-scopes" role="tablist" aria-label="Filter results">
          {s.tabs.map((t) => (
            <button key={t.id} type="button" role="tab" aria-selected={s.activeScope === t.id} className="dk-search-scope" onClick={() => s.setScope(t.id)}>
              <span>{t.label}</span>
              {t.count > 0 && <span className="dk-search-scope-n tabular">{t.count}</span>}
            </button>
          ))}
        </div>
      )}
      <div key={s.activeScope} className="dk-search-view">{scopeView[s.activeScope]}</div>
    </div>
  );
}
