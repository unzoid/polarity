import { useState } from "react";
import type { Anime } from "../../lib/anime";
import { useT } from "../../lib/i18n";
import { setPrefs, usePref } from "../../lib/settings";
import { ChevronDown } from "../icons";
import { Img } from "../Img";
import { Segmented } from "../Segmented";
import { Chip } from "../ui/Chip";
import { EmptyState } from "../ui/EmptyState";

/** Characters with their voice actors (Japanese or English), folded away until asked for, then staff. */
export function AnimeCharacters({ anime }: { anime: Anime }) {
  const t = useT();
  const lang = usePref("animeVoices");
  const edges = anime.characters.edges;
  const staff = anime.staff.edges;
  const [actorsOpen, setActorsOpen] = useState(false);
  if (!edges.length && !staff.length) return <EmptyState>{t("anime.cast.empty")}</EmptyState>;
  const toggleAria = actorsOpen
    ? (edges.length > 0 ? t("anime.cast.hideCharactersAria") : t("anime.cast.hideStaffAria"))
    : (edges.length > 0 ? t("anime.cast.showCharactersAria") : t("anime.cast.showStaffAria"));
  return (
    <section className="anime-characters-wrap" data-expanded={actorsOpen}>
      <div className="anime-cast-heading">
        <h2 className="t-title2">{edges.length > 0 ? t("anime.cast.heading") : t("anime.cast.staff")}</h2>
        <Chip type="button" variant="badge" className="anime-cast-toggle" aria-expanded={actorsOpen} aria-controls={`anime-cast-${anime.id}`} aria-label={toggleAria} onClick={() => setActorsOpen((o) => !o)}>
          {actorsOpen ? t("anime.cast.hide") : t("anime.cast.show")}<ChevronDown size={18} />
        </Chip>
      </div>
      <div id={`anime-cast-${anime.id}`} className="anime-cast-content" hidden={!actorsOpen}>
        {actorsOpen && edges.length > 0 && (
          <>
            <div className="anime-episodes-bar">
              <span className="t-callout muted">{t("anime.cast.voices")}</span>
              <Segmented label={t("anime.cast.voiceLanguageAria")} value={lang} onChange={(v) => setPrefs({ animeVoices: v })} options={[{ id: "japanese", label: t("anime.cast.japanese") }, { id: "english", label: t("anime.cast.english") }]} />
            </div>
            <div className="anime-characters">
              {edges.map((e) => {
                const va = (lang === "english" ? e.en : e.ja)[0];
                return (
                  <div key={e.node.id} className="anime-character">
                    <span className="anime-character-side">
                      <Img src={e.node.image?.large ?? undefined} alt="" className="anime-character-img" />
                      <span className="anime-character-text">
                        <span className="t-callout anime-character-name">{e.node.name.full}</span>
                        <span className="t-caption muted">{e.role === "MAIN" ? t("anime.cast.roleMain") : e.role === "SUPPORTING" ? t("anime.cast.roleSupporting") : t("anime.cast.roleBackground")}</span>
                      </span>
                    </span>
                    {va && (
                      <span className="anime-character-side anime-character-va">
                        <span className="anime-character-text">
                          <span className="t-callout anime-character-name">{va.name.full}</span>
                          <span className="t-caption muted">{va.name.native ?? (lang === "english" ? t("anime.cast.english") : t("anime.cast.japanese"))}</span>
                        </span>
                        <Img src={va.image?.large ?? undefined} alt="" className="anime-character-img" />
                      </span>
                    )}
                  </div>
                );
              })}
            </div>
          </>
        )}
        {actorsOpen && staff.length > 0 && (
          <>
            {edges.length > 0 && <h3 className="details-label anime-staff-label">{t("anime.cast.staff")}</h3>}
            <div className="anime-staff">
              {staff.map((s) => <div key={`${s.node.id}/${s.role}`} className="anime-staff-item"><span className="t-callout">{s.node.name.full}</span><span className="t-caption muted">{s.role}</span></div>)}
            </div>
          </>
        )}
      </div>
    </section>
  );
}
