import { Sheet } from "../components/Sheet";
import { RecentEpisodesList } from "../components/shared/shell";
import { useT } from "../lib/i18n";
import { notifications } from "./store";

/** Recent episodes of followed shows, newest first; a tap opens the show on that episode. */
export function NotificationsSheet() {
  const t = useT();
  const open = notifications.use();
  return (
    <Sheet open={open} onClose={() => notifications.set(false)} title={t("social.notifications")} full closeButton>
      {open && (
        <RecentEpisodesList
          prefix="ph-notes"
          listClass="ph-notes"
          loadingNode={<div className="ph-notes-empty" aria-busy><span className="ph-spinner" /></div>}
          emptyNode={<div className="ph-notes-empty"><p>{t("social.notifications.emptyHint")}</p></div>}
          onPick={() => notifications.set(false)}
        />
      )}
    </Sheet>
  );
}
