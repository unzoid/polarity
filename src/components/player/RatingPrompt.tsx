import { useEffect, useState } from "react";
import { useT } from "../../lib/i18n";
import { dismissRating, lastReleased, ratingDismissed, shouldAskRating, type RatingAskState, type RatingService } from "../../lib/playback/ratingPrompt";
import { usePrefs } from "../../lib/settings/prefs";
import { simklRatings, useSimklLink, useSimklTitle } from "../../lib/simkl";
import { traktRatings, useTraktLink, useTraktRating } from "../../lib/trakt";
import type { ContentType, Meta } from "../../lib/types";
import { Check, Close } from "../icons";
import { IconButton } from "../ui/Button";

const SCALE = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
export const RATED_SHOWN_MS = 2500;

export function PlayerRatingPrompt({
  state, meta, type, metaId, videoId,
}: {
  state: Omit<RatingAskState, "enabled" | "type" | "lastReleased" | "dismissed" | "services">;
  meta: Meta | undefined;
  type: ContentType;
  metaId: string;
  videoId: string;
}) {
  const { askRating } = usePrefs();
  const item = { id: metaId, type };
  const trakt = useTraktRating(item);
  const simkl = useSimklTitle(item);
  const { space: traktSpace } = useTraktLink();
  const { space: simklSpace } = useSimklLink();
  const services: (RatingService & { name: string; rate?: (n: number) => void })[] = [
    { name: "Trakt", linked: !!trakt, known: !!trakt && traktRatings(traktSpace) !== undefined, rating: trakt?.rating ?? null, rate: trakt?.rate },
    { name: "Simkl", linked: !!simkl, known: !!simkl && simklRatings(simklSpace) !== undefined, rating: simkl?.rating ?? null, rate: simkl?.rate },
  ];
  const [dismissed, setDismissed] = useState(() => ratingDismissed(metaId));
  useEffect(() => setDismissed(ratingDismissed(metaId)), [metaId]);
  const ask = shouldAskRating({ ...state, enabled: askRating, type, lastReleased: type === "movie" || lastReleased(meta, videoId), dismissed, services });
  const linked = services.filter((s) => s.linked);
  return (
    <RatingPrompt
      shown={ask}
      title={meta?.name ?? ""}
      services={linked.map((s) => s.name)}
      onRate={(n) => linked.forEach((s) => s.rate?.(n))}
      onDismiss={() => { dismissRating(metaId); setDismissed(true); }}
    />
  );
}

export function RatingPrompt({
  shown, title, services, onRate, onDismiss,
}: {
  shown: boolean;
  title: string;
  services: string[];
  onRate: (rating: number) => void;
  onDismiss: () => void;
}) {
  const t = useT();
  const [rated, setRated] = useState<number | null>(null);
  useEffect(() => {
    if (rated === null) return;
    const timer = window.setTimeout(() => setRated(null), RATED_SHOWN_MS);
    return () => window.clearTimeout(timer);
  }, [rated]);
  if (!(shown || rated !== null) || !title) return null;
  const to = services.length === 2 ? t("common.pairAnd", { a: services[0], b: services[1] }) : services.join(", ");
  return (
    <section className="rating-prompt" aria-label={t("player.rating.rateTitle", { title })}>
      {rated !== null ? (
        <p className="rating-prompt-done t-callout" role="status">
          <Check size={16} aria-hidden /> {t("player.rating.ratedResult", { rating: rated, service: to })}
        </p>
      ) : (
        <>
          <div className="rating-prompt-head">
            <div className="rating-prompt-text">
              <span className="rating-prompt-kicker">{t("player.rating.onService", { service: to })}</span>
              <h2 className="rating-prompt-title">{t("player.rating.rateTitle", { title })}</h2>
            </div>
            <IconButton variant="glass" className="rating-prompt-dismiss" onClick={onDismiss} label={t("common.dismiss")}><Close size={16} /></IconButton>
          </div>
          <div className="rating-prompt-scale" role="group" aria-label={t("player.rating.scaleAria")}>
            {SCALE.map((n) => (
              <button key={n} className="rating-prompt-score pressable tabular" aria-label={t("player.rating.scoreAria", { score: n })} onClick={() => { onRate(n); setRated(n); }}>
                {n}
              </button>
            ))}
          </div>
        </>
      )}
    </section>
  );
}
