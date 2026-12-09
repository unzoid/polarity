import { api } from "../lib/api";
import { useT } from "../lib/i18n";
import { scoreTone } from "../lib/ui";
import { Tip } from "./ui/Tooltip";

/** The title's IMDb page, for IMDb ids (`tt…`); undefined for anything else. */
export const imdbUrl = (id: string) => (/^tt\d+$/.test(id) ? `https://www.imdb.com/title/${id}/` : undefined);

/**
 * Score out of 10 as a ring: the arc fills to the score, coloured by band
 * (green ≥ 7, amber ≥ 5, red below), the number set in the middle.
 * The arc draws in once when the title opens.
 */
export function RatingRing({ value, size = 40, imdbId }: { value: string | number; size?: number; imdbId?: string }) {
  const t = useT();
  const score = Math.max(0, Math.min(10, Number(value)));
  if (!Number.isFinite(score) || score <= 0) return null;
  const stroke = 3.5;
  const r = (size - stroke) / 2;
  const c = 2 * Math.PI * r;
  const tone = scoreTone(score);
  const href = imdbId ? imdbUrl(imdbId) : undefined;

  const ring = (
    <span
      className="rating-ring"
      data-tone={tone}
      style={{ width: size, height: size }}
      role="img"
      aria-label={t("detail.ratedOutOfTen", { score: score.toFixed(1) })}
    >
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} aria-hidden>
        <circle className="rating-ring-track" cx={size / 2} cy={size / 2} r={r} strokeWidth={stroke} />
        <circle
          className="rating-ring-arc"
          cx={size / 2}
          cy={size / 2}
          r={r}
          strokeWidth={stroke}
          strokeDasharray={c}
          style={{ "--ring-c": `${c}px`, strokeDashoffset: c * (1 - score / 10) } as React.CSSProperties}
        />
      </svg>
      <span className="rating-ring-value tabular">{score.toFixed(1)}</span>
    </span>
  );
  if (!href) return ring;
  return (
    <Tip content={t("browse.menu.openOnImdb")} side="top">
      <button className="rating-link" onClick={() => void api.openExternal(href)}>
        {ring}
      </button>
    </Tip>
  );
}
