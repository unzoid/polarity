import { useState } from "react";
import { useT } from "../../lib/i18n";
import { unhideTitle, useHiddenTitles } from "../../lib/library/hiddenTitles";
import { Button } from "../ui/Button";
import { ActionRow, Card, RowText } from "./rows";

const FIRST = 12;

export function HiddenTitlesCard() {
  const t = useT();
  const list = useHiddenTitles();
  const [all, setAll] = useState(false);
  return (
    <div data-setting="hiddenTitles">
      <Card title={t("settings.browsing.hiddenTitles.cardTitle")}>
        {!list.length && <div className="settings-row"><RowText title={t("settings.browsing.hiddenTitles.emptyTitle")} caption={t("settings.browsing.hiddenTitles.emptyCaption")} /></div>}
        {(all ? list : list.slice(0, FIRST)).map((h) => (
          <ActionRow key={h.id} title={h.name || h.id} caption={h.type === "movie" ? t("media.movie") : t("settings.browsing.hiddenTitles.showKind")} label={t("settings.browsing.hiddenTitles.unhide")} onClick={() => unhideTitle(h.id)} />
        ))}
        {list.length > FIRST && (
          <div className="settings-row">
            <RowText title={all ? t("settings.browsing.hiddenTitles.allShown", { count: list.length }) : t("settings.browsing.hiddenTitles.moreCount", { count: list.length - FIRST })} />
            <Button onClick={() => setAll(!all)}>{all ? t("settings.browsing.hiddenTitles.showFewer") : t("settings.browsing.hiddenTitles.showAll")}</Button>
          </div>
        )}
      </Card>
    </div>
  );
}
