import { useT } from "../../lib/i18n";
import { hideTitle, unhideTitle, useIsHidden } from "../../lib/library/hiddenTitles";
import type { MetaPreview } from "../../lib/types";
import { Hidden } from "../icons";
import { Button, IconButton } from "../ui/Button";
import { Tip } from "../ui/Tooltip";

/** The title page's "Hide This Title" (lib/library/hiddenTitles.ts): a glyph button in its action row. */
export function HideTitleButton({ item }: { item: MetaPreview }) {
  const t = useT();
  const hidden = useIsHidden(item.id);
  const label = hidden ? t("browse.menu.unhideTitle") : t("browse.menu.hideTitle");
  return (
    <Tip content={label} side="top">
      <IconButton variant="glass" label={label} aria-pressed={hidden} onClick={() => (hidden ? unhideTitle(item.id) : hideTitle(item))}>
        <Hidden size={20} />
      </IconButton>
    </Tip>
  );
}

/** Under a hidden title's actions: that it's hidden, and Unhide. */
export function HiddenTitleNote({ item }: { item: MetaPreview }) {
  const t = useT();
  if (!useIsHidden(item.id)) return null;
  return (
    <p className="detail-hidden-note t-callout" role="status">
      <Hidden size={18} aria-hidden />
      <span>{t("detail.hiddenNote")}</span>
      <Button size="sm" variant="glass" onClick={() => unhideTitle(item.id)}>
        {t("detail.unhide")}
      </Button>
    </p>
  );
}
