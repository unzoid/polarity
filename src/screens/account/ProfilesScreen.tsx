import "../../styles/account.css";
import { ArrowLeft, Check, Edit, Lock, Plus } from "../../components/icons";
import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type FormEvent, type KeyboardEvent } from "react";
import { Avatar } from "../../components/Avatar";
import { Button } from "../../components/ui/Button";
import { TextField } from "../../components/ui/TextField";
import { BusyRing } from "../../components/BusyLabel";
import { AVATAR_GROUPS, type AvatarId, AVATARS, nextAvatar, type Profile, useAccount } from "../../lib/account";
import { hasPin } from "../../lib/account/profileRules";
import { errorMessage } from "../../lib/errors";
import { canPreloadChunks, prefersReducedMotion } from "../../lib/ui";
import { AccountShell } from "./AccountShell";
import { flyToNavbar, waitForNavbarTarget } from "./profileHandoff";
import { useGuard } from "../../components/profileLock/useGuard";
import { ProfileLockRows } from "../../components/profileLock/ProfileLockRows";
import { isTvMode } from "../../tv/tvMode";

const MAX_PROFILES = 5;
const AVATARS_BY_GROUP = AVATAR_GROUPS.map((g) => ({
  ...g,
  items: AVATARS.filter((a) => a.group === g.id),
}));

type View = { name: "pick" | "manage" } | { name: "edit"; profile: Profile | null };

/**
 * Left/right (and up/down) move between tiles, like a TV remote. In TV mode the arrows move around the
 * whole screen instead (AccountShell), so up and down reach Sign Out and Manage Profiles.
 */
function moveFocus(e: KeyboardEvent<HTMLElement>) {
  const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
  if (!step || isTvMode()) return;
  const items = [...e.currentTarget.querySelectorAll<HTMLElement>("[data-tile]:not(:disabled)")];
  const i = items.indexOf(document.activeElement as HTMLElement);
  const next = items[i === -1 ? 0 : (i + step + items.length) % items.length];
  if (next) {
    e.preventDefault();
    next.focus();
  }
}

/** "Who's watching?" plus managing profiles (add, rename, icon, delete). */
export function ProfilesScreen({ initial = "pick", leaving = false }: { initial?: "pick" | "manage"; leaving?: boolean }) {
  const account = useAccount();
  const [view, setView] = useState<View>({ name: initial });
  const [entering, setEntering] = useState<string | null>(null);
  const guard = useGuard();
  const chosenArt = useRef<HTMLSpanElement>(null);
  const flown = useRef(false);
  const [handoffGo, setHandoffGo] = useState(false);
  const managing = view.name === "manage";

  // Warm the active Home shell chunk while on "Who's watching?" so first-boot handoff doesn't stall on module loading.
  useEffect(() => {
    if (!canPreloadChunks()) return;
    void import("../../App")
      .then((m) => {
        void m.preloadActiveShell();
      })
      .catch(() => {});
  }, []);

  useLayoutEffect(() => {
    if (!leaving) {
      flown.current = false;
      setHandoffGo(false);
      return;
    }
    const avatar = chosenArt.current?.querySelector<HTMLElement>(".avatar");
    if (!avatar || flown.current || prefersReducedMotion()) {
      setHandoffGo(true);
      return;
    }
    document.documentElement.dataset.profileHandoff = "";
    // Let MainApp + Home finish mounting their navbar avatar (observed via MutationObserver,
    // without rAF getBoundingClientRect polling) before starting the 500ms flight and fade.
    const cancel = waitForNavbarTarget(() => {
      setHandoffGo(true);
      if (flyToNavbar(avatar)) flown.current = true;
      else delete document.documentElement.dataset.profileHandoff;
    });
    return () => {
      cancel();
      if (!flown.current) delete document.documentElement.dataset.profileHandoff;
    };
  }, [leaving]);

  if (view.name === "edit") {
    return (
      <AccountShell>
        <ProfileEditor
          profile={view.profile}
          canDelete={!!view.profile && account.profiles.length > 1}
          done={() => setView({ name: "manage" })}
        />
      </AccountShell>
    );
  }

  const choose = async (p: Profile) => {
    if (managing) return (await guard.manage()) && setView({ name: "edit", profile: p });
    // Its PIN first, if it has one (the profile's tile stays as it is until then).
    if (!(await guard.enter(p))) return;
    setEntering(p.id);
    try {
      await account.chooseProfile(p);
    } catch (e) {
      // Only a failure brings the others back; once in, the chosen one stays alone while the screen leaves.
      setEntering(null);
      throw e;
    }
  };

  const highlighted = account.profiles.find((p) => p.id === account.lastProfileId)?.id ?? account.profiles[0]?.id;

  return (
    <AccountShell
      leaving={leaving}
      handoffGo={handoffGo}
      header={
        <button className="account-bar-link" onClick={() => void account.signOut()}>
          Sign Out
        </button>
      }
    >
      {/* Managing is a mode of the same screen: Done and Manage Profiles change it in place (#93). */}
      <div className="profiles" data-choosing={!!entering || undefined}>
        <h1 className="profiles-title">{managing ? "Manage Profiles" : "Who's watching?"}</h1>
        <ul className="profiles-grid" onKeyDown={moveFocus}>
          {account.profiles.map((p, i) => (
            <li key={p.id} style={{ "--i": i } as CSSProperties} data-chosen={entering === p.id || undefined}>
              <button
                data-tile
                className="profile-tile"
                data-managing={managing}
                data-entering={entering === p.id}
                onClick={() => void choose(p)}
                disabled={!!entering}
                autoFocus={p.id === highlighted}
                data-nav-default={p.id === highlighted || undefined}
                aria-label={managing ? `Edit ${p.name}` : p.name}
              >
                <span className="profile-tile-art" ref={entering === p.id ? chosenArt : undefined}>
                  <Avatar id={p.avatar} />
                  {hasPin(p) && (
                    <span className="profile-tile-lock" aria-hidden>
                      <Lock size={12} />
                    </span>
                  )}
                  <span className="profile-tile-overlay profile-tile-edit" aria-hidden>
                    <span className="profile-tile-pencil">
                      <Edit size={22} strokeWidth={2.25} />
                    </span>
                  </span>
                  {entering === p.id && !leaving && (
                    <span className="profile-tile-overlay profile-tile-busy">
                      <BusyRing size={28} />
                    </span>
                  )}
                </span>
                <span className="profile-tile-name">{p.name}</span>
              </button>
            </li>
          ))}
          {account.profiles.length < MAX_PROFILES && (
            <li style={{ "--i": account.profiles.length } as CSSProperties}>
              <button
                data-tile
                className="profile-tile profile-add"
                onClick={() => void guard.manage().then((ok) => ok && setView({ name: "edit", profile: null }))}
                disabled={!!entering}
              >
                <span className="profile-tile-art">
                  <Plus size={52} strokeWidth={1.5} />
                </span>
                <span className="profile-tile-name">Add Profile</span>
              </button>
            </li>
          )}
        </ul>
        <div className="profiles-actions">
          {managing ? (
            <Button variant="primary" size="sm" onClick={() => setView({ name: "pick" })}>
              Done
            </Button>
          ) : (
            <Button variant="outline" size="sm" onClick={() => void guard.manage().then((ok) => ok && setView({ name: "manage" }))}>
              <Edit size={16} strokeWidth={2.25} />
              Manage Profiles
            </Button>
          )}
        </div>
      </div>
    </AccountShell>
  );
}

export function ProfileEditor({
  profile,
  canDelete,
  done,
}: {
  profile: Profile | null;
  canDelete: boolean;
  done: () => void;
}) {
  const account = useAccount();
  const [name, setName] = useState(profile?.name ?? "");
  const [avatar, setAvatar] = useState<AvatarId>(
    profile?.avatar ?? nextAvatar(account.profiles.map((p) => p.avatar)),
  );
  const [picking, setPicking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = async (fn: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await fn();
      done();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  };

  const save = (e: FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) return setError("Give the profile a name.");
    void run(() =>
      profile
        ? account.updateProfile(profile.id, { name: trimmed, avatar })
        : account.createProfile({ name: trimmed, avatar }),
    );
  };

  if (picking) {
    return (
      <IconPicker
        name={name.trim() || "New profile"}
        current={avatar}
        taken={account.profiles.filter((p) => p.id !== profile?.id).map((p) => p.avatar)}
        onPick={(id) => {
          setAvatar(id);
          setPicking(false);
        }}
        onBack={() => setPicking(false)}
      />
    );
  }

  return (
    <form className="profile-editor" onSubmit={save}>
      <h1 className="profiles-title">{profile ? "Edit Profile" : "Add Profile"}</h1>
      <div className="profile-editor-body">
        <button
          type="button"
          className="profile-editor-avatar"
          onClick={() => setPicking(true)}
          aria-label="Change profile icon"
        >
          <Avatar id={avatar} />
          <span className="profile-editor-avatar-badge">
            <Edit size={14} strokeWidth={2.5} />
          </span>
        </button>
        <div className="profile-editor-fields">
          <TextField
            look="block"
            className="profile-editor-name"
            value={name}
            onChange={setName}
            placeholder="Name"
            maxLength={40}
            autoFocus
            spellCheck={false}
            aria-label="Profile name"
          />
          <button type="button" className="auth-link" onClick={() => setPicking(true)}>
            Change Icon
          </button>
          {error && (
            <p className="auth-error" role="alert">
              {error}
            </p>
          )}
        </div>
      </div>
      {/* Kept as each is changed, apart from Save: the profile as the account has it now. */}
      {profile && <ProfileLockRows profile={account.profiles.find((p) => p.id === profile.id) ?? profile} />}
      <div className="profile-editor-actions">
        <Button variant="primary" size="sm" type="submit" disabled={busy} busy={busy}>
          Save
        </Button>
        <Button variant="outline" size="sm" type="button" onClick={done} disabled={busy}>
          Cancel
        </Button>
        {canDelete &&
          profile &&
          (confirmDelete ? (
            <Button variant="danger" size="sm" type="button" disabled={busy} onClick={() => void run(() => account.deleteProfile(profile.id))}>
              Delete Profile and History
            </Button>
          ) : (
            <Button variant="outline" size="sm" type="button" disabled={busy} onClick={() => setConfirmDelete(true)}>
              Delete Profile
            </Button>
          ))}
      </div>
    </form>
  );
}

/**
 * Full-page icon chooser, grouped into rows. `bare`: the icons alone, inside something that has its own header and
 * Back (the profile sheet's Edit Profile, ProfileEditSheet.tsx).
 */
function moveRadioFocus(e: KeyboardEvent<HTMLElement>) {
  if (isTvMode()) return;
  const cols = getComputedStyle(e.currentTarget).gridTemplateColumns.split(" ").filter(Boolean).length || 1;
  const step = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: cols, ArrowUp: -cols }[e.key];
  if (!step) return;
  const items = [...e.currentTarget.querySelectorAll<HTMLElement>("[role=radio]:not(:disabled)")];
  const i = items.indexOf(document.activeElement as HTMLElement);
  if (i < 0) return;
  const next =
    e.key === "ArrowRight" || e.key === "ArrowLeft"
      ? items[(i + step + items.length) % items.length]
      : items[i + step];
  if (next) {
    e.preventDefault();
    next.focus();
  }
}

const IconPickerGroup = memo(function IconPickerGroup({
  group,
  current,
  takenSet,
  onPick,
}: {
  group: (typeof AVATARS_BY_GROUP)[number];
  current: AvatarId;
  takenSet: ReadonlySet<string>;
  onPick: (id: AvatarId) => void;
}) {
  const [stop, setStop] = useState<AvatarId | undefined>(undefined);
  const activeStop = stop ?? (group.items.some((a) => a.id === current) ? current : group.items[0]?.id);
  return (
    <section className="icon-picker-group">
      <h2>{group.name}</h2>
      <div className="icon-picker-row" role="radiogroup" aria-label={group.name} onKeyDown={moveRadioFocus}>
        {group.items.map((a) => (
          <button
            type="button"
            key={a.id}
            data-tile
            role="radio"
            aria-checked={a.id === current}
            aria-label={a.id}
            tabIndex={a.id === activeStop ? 0 : -1}
            className="icon-choice"
            onFocus={() => setStop((prev) => (prev === a.id ? prev : a.id))}
            onClick={() => onPick(a.id)}
            autoFocus={a.id === current}
          >
            <Avatar id={a.id} />
            {a.id === current ? (
              <span className="icon-choice-check">
                <Check size={14} strokeWidth={3} />
              </span>
            ) : (
              takenSet.has(a.id) && <span className="icon-choice-taken">In use</span>
            )}
          </button>
        ))}
      </div>
    </section>
  );
});

export function IconPicker({
  name,
  current,
  taken,
  onPick,
  onBack,
  bare = false,
}: {
  name: string;
  current: AvatarId;
  taken: string[];
  onPick: (id: AvatarId) => void;
  onBack: () => void;
  bare?: boolean;
}) {
  const takenSet = useMemo(() => new Set(taken), [taken]);
  const handlePick = useCallback((id: AvatarId) => onPick(id), [onPick]);
  return (
    <div className="icon-picker" data-bare={bare || undefined}>
      {!bare && (
        <header className="icon-picker-head">
          <button type="button" className="auth-back pressable" onClick={onBack}>
            <ArrowLeft size={16} strokeWidth={2.5} />
            Back
          </button>
          <div className="icon-picker-heading">
            <h1 className="profiles-title">Choose an Icon</h1>
            <span className="icon-picker-for">
              {name}
              <Avatar id={current} />
            </span>
          </div>
        </header>
      )}
      {AVATARS_BY_GROUP.map((g) => (
        <IconPickerGroup key={g.id} group={g} current={current} takenSet={takenSet} onPick={handlePick} />
      ))}
    </div>
  );
}
