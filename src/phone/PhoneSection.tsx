import { MediaSection } from "../components/shared/browseSection";
import type { ContentType } from "../lib/types";
import { Carousel } from "./PhoneHome";
import { Poster, PosterSkeletons } from "./Rows";

export function PhoneSection(props: { type: ContentType; catalog?: string; genre?: string; addon?: string; onBack: () => void }) {
  return (
    <MediaSection
      mode="phone"
      {...props}
      renderHero={({ heroKey, items, onShown, kicker }) => <Carousel key={heroKey} items={items} onShown={onShown} wide kicker={kicker} />}
      renderPoster={(m) => <Poster key={`${m.type}:${m.id}`} item={m} />}
      renderSkeletons={() => <PosterSkeletons count={6} />}
    />
  );
}
