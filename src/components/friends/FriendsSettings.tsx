import { useState } from "react";
import type { FriendPrivacy } from "../../lib/account";
import { errorMessage } from "../../lib/errors";
import { friends, friendsAvailable, setFriendsOpen, useFriends } from "../../lib/friends";
import { closeSettings } from "../../lib/settings";
import { Dropdown } from "../Dropdown";
import { Users } from "../icons";
import { Card, LinkRow, PickRow, ToggleRow } from "../settings/rows";

type Who = "friends" | "nobody";
const WHO = [{ value: "friends" as Who, label: "Friends" }, { value: "nobody" as Who, label: "Nobody" }];

export function FriendsSettings() {
  const state = useFriends();
  const [error, setError] = useState<string | null>(null);
  if (!friendsAvailable() || !state.profileId) return null;
  const s = state.settings;
  const run = (p: Promise<unknown>) => {
    setError(null);
    p.catch((e) => setError(errorMessage(e)));
  };
  const privacy = (patch: Partial<FriendPrivacy>) => run(friends.setPrivacy(patch));
  return (
    <Card title="Friends">
      <ToggleRow setting="friendsEnabled" title="Friends" checked={!!s} disabled={!state.checked} onChange={(on) => run(friends.setOn(on))} />
      {s && (
        <>
          <PickRow setting="friendsOnline" title="Who sees you're online">
            <Dropdown label="Who sees you're online" value={s.online ? "friends" : "nobody"} onChange={(v) => privacy({ online: v === "friends" })} options={WHO} />
          </PickRow>
          <PickRow setting="friendsWatching" title="Who sees what you watch">
            <Dropdown label="Who sees what you watch" value={s.watching ? "friends" : "nobody"} onChange={(v) => privacy({ watching: v === "friends" })} options={WHO} />
          </PickRow>
          <ToggleRow setting="friendsJoin" title="Friends can join your watch party" checked={s.join && s.online} disabled={!s.online} onChange={(join) => privacy({ join })} />
          <LinkRow icon={Users} title="Friend list" onClick={() => (closeSettings(), setFriendsOpen(true))} />
        </>
      )}
      {(error ?? state.error) && <p className="settings-error">{error ?? state.error}</p>}
    </Card>
  );
}
