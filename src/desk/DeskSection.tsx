import { MediaSection } from "../components/shared/browseSection";
import type { ContentType } from "../lib/types";
import { BarActions } from "./Bar";
import { Billboard } from "./DeskHome";
import type { Chrome } from "./Nav";
import { Poster, PosterSkeletons } from "./Rows";

export function DeskSection(props: { type: ContentType; catalog?: string; genre?: string; addon?: string; onBack: () => void; chrome: Chrome }) {
  return (
    <MediaSection
      mode="desk"
      {...props}
      barActions={<BarActions />}
      renderHero={({ heroKey, items, onShown, kicker }) => <Billboard key={heroKey} items={items} onShown={onShown} kicker={kicker} />}
      renderPoster={(m) => <Poster key={`${m.type}:${m.id}`} item={m} />}
      renderSkeletons={() => <PosterSkeletons count={7} />}
    />
  );
}
