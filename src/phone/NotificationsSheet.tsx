import { Sheet } from "../components/Sheet";
import { RecentEpisodesList } from "../components/shared/shell";
import { notifications } from "./store";

/** Recent episodes of followed shows, newest first; a tap opens the show on that episode. */
export function NotificationsSheet() {
  const open = notifications.use();
  return (
    <Sheet open={open} onClose={() => notifications.set(false)} title="Notifications" full closeButton>
      {open && (
        <RecentEpisodesList
          prefix="ph-notes"
          listClass="ph-notes"
          loadingNode={<div className="ph-notes-empty" aria-busy><span className="ph-spinner" /></div>}
          emptyNode={<div className="ph-notes-empty"><p>New episodes of the shows you follow show up here.</p></div>}
          onPick={() => notifications.set(false)}
        />
      )}
    </Sheet>
  );
}
