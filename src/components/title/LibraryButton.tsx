import { useT } from "../../lib/i18n";
import { useInLibrary, useToggleLibrary } from "../../lib/net";
import type { MetaPreview } from "../../lib/types";
import { Check, Plus } from "../icons";
import { SwapIcon } from "../SwapIcon";
import { Button, IconButton } from "../ui/Button";
import { Tip } from "../ui/Tooltip";

/** Whether `item` is in the Library (undefined until that's known), what toggling it says, and toggling it. */
export function useLibraryToggle(item: MetaPreview) {
  const t = useT();
  const inLibrary = useInLibrary(item.id);
  const toggle = useToggleLibrary();
  return { inLibrary, label: inLibrary ? t("library.removeFromLibrary") : t("detail.addToLibrary"), toggle: () => toggle.mutate(item) };
}

/**
 * Add to or remove from the Library (docs/ui-components.md U5): the + / ✓ button of the heroes and title pages.
 * `labelled`: a pill with its word beside the glyph, for a phone's featured card (Play | Save, side by side).
 */
export function LibraryButton({ item, labelled = false }: { item: MetaPreview; labelled?: boolean }) {
  const t = useT();
  const { inLibrary, label, toggle } = useLibraryToggle(item);
  const glyph = <SwapIcon state={inLibrary === undefined ? undefined : inLibrary ? "in" : "out"}>{inLibrary ? <Check size={20} /> : <Plus size={20} />}</SwapIcon>;
  if (labelled) {
    return (
      <Button variant="glass" onClick={toggle} aria-label={label} aria-pressed={inLibrary}>
        {glyph}
        {inLibrary ? t("detail.saved") : t("common.save")}
      </Button>
    );
  }
  return (
    <Tip content={label} side="top">
      <IconButton variant="glass" onClick={toggle} label={label} aria-pressed={inLibrary}>
        {glyph}
      </IconButton>
    </Tip>
  );
}
