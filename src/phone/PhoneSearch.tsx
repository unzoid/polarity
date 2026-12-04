import { useDeferredValue, useMemo, useRef, useState } from "react";
import { AnimeSearchPoster, interleave, SearchClearButton, useBasicSearch, useDebouncedValue, useSearchInputFocus } from "../components/shared/browseSearch";
import { addRecentSearch, searchMinLength, setSearchText, useSearchText } from "../lib/catalog";
import { useNavigation } from "../lib/router";
import { openSettings } from "../lib/settings";
import { SearchStart } from "../screens/Search";
import { IconBell, IconDownload, IconSearch, IconSettings } from "./icons";
import { PosterSkeletons, Row } from "./Rows";
import { notifications } from "./store";

export function PhoneSearch({ active }: { active: boolean }) {
  const text = useSearchText();
  const [focused, setFocused] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const { navigate } = useNavigation();
  useSearchInputFocus(active, input);
  const query = text.trim();
  return (
    <div className="ph-tab-page ph-search">
      <div className="ph-scroll" ref={scroller} onTouchMove={() => document.activeElement === input.current && input.current?.blur()}>
        <header className="ph-search-head">
          <h1>Search</h1>
          <div className="ph-head-actions">
            <button type="button" className="ph-icon-btn" aria-label="Downloads" onClick={() => navigate({ name: "library-collection", view: "downloads" })}><IconDownload size={26} /></button>
            <button type="button" className="ph-icon-btn" aria-label="Notifications" onClick={() => notifications.set(true)}><IconBell size={26} /></button>
            <button type="button" className="ph-icon-btn" aria-label="Settings" onClick={() => openSettings()}><IconSettings size={26} /></button>
          </div>
        </header>
        <div className="ph-search-bar">
          <label className="ph-search-field">
            <IconSearch size={22} />
            <input
              ref={input}
              type="search"
              aria-label="Search"
              enterKeyHint="search"
              autoComplete="off"
              autoCorrect="off"
              spellCheck={false}
              placeholder="Search shows, movies, anime…"
              value={text}
              onChange={(e) => setSearchText(e.target.value)}
              onFocus={() => setFocused(true)}
              onBlur={() => setFocused(false)}
              onKeyDown={(e) => { if (e.key === "Enter") { if (query) addRecentSearch(query); input.current?.blur(); } }}
            />
            {text && <SearchClearButton className="ph-search-clear" stroke="#2d2d2d" inputRef={input} />}
          </label>
          <button
            type="button"
            className="ph-search-cancel"
            data-shown={focused || undefined}
            tabIndex={focused ? 0 : -1}
            onPointerDown={(e) => e.preventDefault()}
            onClick={() => { setSearchText(""); input.current?.blur(); }}
          >
            Cancel
          </button>
        </div>
        {query.length >= searchMinLength(query) ? <Results text={query} /> : <div className="ph-search-start"><SearchStart /></div>}
      </div>
    </div>
  );
}

function Results({ text }: { text: string }) {
  const deferred = useDeferredValue(useDebouncedValue(text, 220));
  const { data, isError, refetch, animeEnabled, anime, movies, series } = useBasicSearch(deferred);
  const top = useMemo(() => interleave(series ?? [], movies ?? []).slice(0, 12), [series, movies]);

  if (isError) {
    return <div className="ph-search-state"><p>Search isn't working right now.</p><button type="button" className="ph-btn ph-btn-glass" onClick={() => void refetch()}>Try Again</button></div>;
  }
  if (!data) return <div className="ph-search-state" aria-busy><span className="ph-spinner" aria-label="Searching" /></div>;
  if (!top.length && !anime.items?.length && !anime.loading) {
    return <div className="ph-search-state"><h2>Oh darn. We don't have that.</h2><p>Try searching for another show, movie or anime.</p></div>;
  }
  return (
    <div className="ph-rows ph-results" onClickCapture={(e) => (e.target as HTMLElement).closest(".ph-poster") && addRecentSearch(deferred)}>
      {top.length > 0 && <Row title="Top Results" items={top} />}
      {!!series?.length && <Row title="Shows" items={series} />}
      {!!movies?.length && <Row title="Movies" items={movies} />}
      {animeEnabled && (anime.loading || !!anime.items?.length) && (
        <Row title={anime.title}>{anime.items ? anime.items.map((a) => <AnimeSearchPoster key={a.id} prefix="ph" anime={a} />) : <PosterSkeletons />}</Row>
      )}
    </div>
  );
}
