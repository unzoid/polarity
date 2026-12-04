import "../../styles/account.css";
import { memo, useId, useState, type CSSProperties, type FormEvent, type KeyboardEvent } from "react";
import { Avatar } from "../../components/Avatar";
import { Check } from "../../components/icons";
import { Button } from "../../components/ui/Button";
import { TextField } from "../../components/ui/TextField";
import { AVATAR_GROUPS, type AvatarId, AVATARS, useAccount } from "../../lib/account";
import { errorMessage } from "../../lib/errors";
import { AccountShell } from "./AccountShell";

const AVATARS_BY_GROUP = AVATAR_GROUPS.map((g, gi) => ({
  ...g,
  gi,
  items: AVATARS.filter((a) => a.group === g.id),
}));

/** Arrow keys move through the icon grid, like a TV remote. */
function moveFocus(e: KeyboardEvent<HTMLElement>) {
  const cols = getComputedStyle(e.currentTarget).gridTemplateColumns.split(" ").filter(Boolean).length || 1;
  const step = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: cols, ArrowUp: -cols }[e.key];
  if (!step) return;
  const items = [...e.currentTarget.querySelectorAll<HTMLElement>("[role=radio]")];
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

const OnboardingIconGroup = memo(function OnboardingIconGroup({
  group,
  avatar,
  onSelect,
}: {
  group: (typeof AVATARS_BY_GROUP)[number];
  avatar: AvatarId;
  onSelect: (id: AvatarId) => void;
}) {
  const [stop, setStop] = useState<AvatarId | undefined>(undefined);
  const activeStop = stop ?? (group.items.some((a) => a.id === avatar) ? avatar : group.items[0]?.id);
  return (
    <section className="onboard-group" style={{ "--i": group.gi } as CSSProperties}>
      <h2>{group.name}</h2>
      <div className="onboard-row" role="radiogroup" aria-label={group.name} onKeyDown={moveFocus}>
        {group.items.map((a) => (
          <button
            type="button"
            key={a.id}
            role="radio"
            aria-checked={a.id === avatar}
            aria-label={a.id}
            tabIndex={a.id === activeStop ? 0 : -1}
            className="onboard-choice"
            onFocus={() => setStop((prev) => (prev === a.id ? prev : a.id))}
            onClick={() => onSelect(a.id)}
          >
            <Avatar id={a.id} />
            {a.id === avatar && (
              <span className="icon-choice-check">
                <Check size={12} strokeWidth={3} />
              </span>
            )}
          </button>
        ))}
      </div>
    </section>
  );
});

/** Memoized avatar picker grid so typing in the Name field never re-renders all avatar SVGs. */
const OnboardingIconGrid = memo(function OnboardingIconGrid({
  avatar,
  onSelect,
}: {
  avatar: AvatarId;
  onSelect: (id: AvatarId) => void;
}) {
  return (
    <div className="onboard-icons">
      {AVATARS_BY_GROUP.map((g) => (
        <OnboardingIconGroup key={g.id} group={g} avatar={avatar} onSelect={onSelect} />
      ))}
    </div>
  );
});

/**
 * Right after a new account's code is confirmed: name the first profile
 * (names don't have to be unique) and pick its icon, then straight in.
 */
export function OnboardingScreen() {
  const account = useAccount();
  const nameId = useId();
  const [name, setName] = useState("");
  const [avatar, setAvatar] = useState<AvatarId>(AVATARS[0].id);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const trimmed = name.trim();

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!trimmed) return setError("Choose a name for your profile.");
    setBusy(true);
    setError(null);
    try {
      await account.createFirstProfile({ name: trimmed, avatar });
    } catch (err) {
      setError(errorMessage(err));
      setBusy(false);
    }
  };

  return (
    <AccountShell
      header={
        <button className="account-bar-link" onClick={() => void account.signOut()} disabled={busy}>
          Use a different email
        </button>
      }
    >
      <form className="onboard" onSubmit={submit} noValidate>
        <div className="onboard-head">
          <span className="onboard-preview" key={avatar}>
            <Avatar id={avatar} />
          </span>
          <div className="onboard-intro">
            <h1 className="auth-title">Set up your profile</h1>
            <p className="auth-sub">
              Pick a name and an icon. You can change both later, and add profiles for others.
            </p>
          </div>
        </div>

        <div className="auth-field">
          <label htmlFor={nameId}>Name</label>
          <TextField
            look="block"
            id={nameId}
            value={name}
            onChange={setName}
            maxLength={40}
            autoComplete="nickname"
            spellCheck={false}
            autoFocus
          />
        </div>

        <OnboardingIconGrid avatar={avatar} onSelect={setAvatar} />

        {error && (
          <p className="auth-error" role="alert">
            {error}
          </p>
        )}
        <Button variant="accent" size="block" className="onboard-submit" type="submit" disabled={busy || !trimmed} busy={busy}>
          Continue
        </Button>
      </form>
    </AccountShell>
  );
}
