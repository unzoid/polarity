import { memo, useCallback } from "react";
import { MediaSection } from "../components/shared/browseSection";
import type { ContentType, MetaPreview } from "../lib/types";
import { Carousel } from "./PhoneHome";
import { Poster, PosterSkeletons } from "./Rows";

export const PhoneSection = memo(function PhoneSection({
  active = true,
  ...props
}: {
  type: ContentType;
  catalog?: string;
  genre?: string;
  addon?: string;
  onBack: () => void;
  active?: boolean;
}) {
  const renderHero = useCallback(
    ({ heroKey, items, onShown, kicker }: { heroKey: string; items: MetaPreview[]; onShown: (i: number) => void; kicker: (i: number) => string }) => (
      <Carousel key={heroKey} items={items} onShown={onShown} active={active} wide kicker={kicker} />
    ),
    [active],
  );
  const renderPoster = useCallback((m: MetaPreview) => <Poster key={`${m.type}:${m.id}`} item={m} />, []);
  const renderSkeletons = useCallback(() => <PosterSkeletons count={6} />, []);
  return <MediaSection mode="phone" {...props} renderHero={renderHero} renderPoster={renderPoster} renderSkeletons={renderSkeletons} />;
});
