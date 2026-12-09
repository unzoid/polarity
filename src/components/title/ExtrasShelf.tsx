import { extraKind, extraStills } from "../../lib/catalog/people";
import { useT } from "../../lib/i18n";
import type { Extra, Meta } from "../../lib/types";
import { Play } from "../icons";
import { openTrailer } from "../Trailer";
import { Card } from "./Card";
import { Shelf } from "./Shelf";

/** Play one of a title's extras in the trailer player. */
export const playExtra = (e: Extra) => openTrailer({ name: e.name, ytId: e.key, ytFirst: true, ytFrom: "TMDB" });

/** A title's extras (featurettes, behind the scenes, clips, trailers) as a landscape shelf. */
export function ExtrasShelf({ meta }: { meta: Pick<Meta, "extras"> }) {
  const t = useT();
  const extras = meta.extras ?? [];
  if (!extras.length) return null;
  return (
    <section className="extras">
      <Shelf title={t("detail.extras")} shape="landscape" items={extras} card={(e) => {
        const kind = extraKind(e.kind, t), stills = extraStills(e);
        return (
          <Card
            key={e.key} shape="landscape" art={stills[0]} artFallbacks={stills.slice(1)} title={e.name} detail={kind} tabular={false} hint={t("detail.playTitle", { title: e.name })} onClick={() => playExtra(e)}
            fallback={<span className="extra-tile"><span className="extra-tile-name">{e.name}</span><span className="extra-tile-kind">{kind}</span></span>}
          >
            <div className="card-art-scrim" /><span className="extra-play" aria-hidden><Play size={15} fill="currentColor" /></span>
          </Card>
        );
      }} />
    </section>
  );
}
