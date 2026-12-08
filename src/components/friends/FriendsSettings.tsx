import { useMemo, useState } from "react";
import type { FriendPrivacy } from "../../lib/account";
import { errorMessage } from "../../lib/errors";
import { friends, friendsAvailable, setFriendsOpen, useFriends } from "../../lib/friends";
import { useT } from "../../lib/i18n";
import { closeSettings } from "../../lib/settings";
import { Dropdown } from "../Dropdown";
import { Users } from "../icons";
import { Card, LinkRow, PickRow, ToggleRow } from "../settings/rows";

type Who = "friends" | "nobody";

export function FriendsSettings() {
  const t = useT();
  const state = useFriends();
  const [error, setError] = useState<string | null>(null);
  const whoOptions = useMemo(
    () => [
      { value: "friends" as Who, label: t("social.friends") },
      { value: "nobody" as Who, label: t("social.nobody") },
    ],
    [t],
  );
  if (!friendsAvailable() || !state.profileId) return null;
  const s = state.settings;
  const run = (p: Promise<unknown>) => {
    setError(null);
    p.catch((e) => setError(errorMessage(e)));
  };
  const privacy = (patch: Partial<FriendPrivacy>) => run(friends.setPrivacy(patch));
  return (
    <Card title={t("social.friends")}>
      <ToggleRow data-setting="friendsEnabled" title={t("social.friends")} checked={!!s} disabled={!state.checked} onChange={(on) => run(friends.setOn(on))} />
      {s && (
        <>
          <PickRow data-setting="friendsOnline" title={t("social.friends.whoSeesOnline")}>
            <Dropdown label={t("social.friends.whoSeesOnline")} value={s.online ? "friends" : "nobody"} onChange={(v) => privacy({ online: v === "friends" })} options={whoOptions} />
          </PickRow>
          <PickRow data-setting="friendsWatching" title={t("social.friends.whoSeesWatching")}>
            <Dropdown label={t("social.friends.whoSeesWatching")} value={s.watching ? "friends" : "nobody"} onChange={(v) => privacy({ watching: v === "friends" })} options={whoOptions} />
          </PickRow>
          <ToggleRow data-setting="friendsJoin" title={t("social.friends.canJoinParty")} checked={s.join && s.online} disabled={!s.online} onChange={(join) => privacy({ join })} />
          <LinkRow icon={Users} title={t("social.friends.friendList")} onClick={() => (closeSettings(), setFriendsOpen(true))} />
        </>
      )}
      {(error ?? state.error) && <p className="settings-error">{error ?? state.error}</p>}
    </Card>
  );
}
