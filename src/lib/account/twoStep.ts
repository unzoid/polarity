/** Two-step sign-in (TOTP), passkeys, and email-change helpers shared by provider, screens, and tests. */
import type { AccountBackend, AccountUser, Authenticator, AuthenticatorSetup, Passkey } from "./backend";

export const TWO_STEP_CODE_LENGTH = 6;
export const tidyCode = (v: string) => v.replace(/\D/g, "").slice(0, TWO_STEP_CODE_LENGTH);
export const isTwoStepCode = (v: string) => new RegExp(`^\\d{${TWO_STEP_CODE_LENGTH}}$`).test(v);
export const groupSecret = (secret: string) => secret.replace(/\s/g, "").replace(/(.{4})(?=.)/g, "$1 ");
export const tidyEmail = (v: string): string | null => { const e = v.trim().toLowerCase(); return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(e) ? e : null; };
export const emailChanged = (user: AccountUser, to: string) => user.email.toLowerCase() === to.toLowerCase();

const SVG_PREFIX = /^data:image\/svg\+xml;(?:utf-8|charset=utf-8),/i;
export function qrImage(qr: string): string {
  const raw = qr.trim();
  const svg = raw.startsWith("<") ? raw : SVG_PREFIX.test(raw) ? raw.replace(SVG_PREFIX, "") : null;
  if (svg !== null) {
    try {
      const text = svg.startsWith("<") ? svg : decodeURIComponent(svg);
      return text.startsWith("<") ? `data:image/svg+xml;charset=utf-8,${encodeURIComponent(text)}` : "";
    } catch { return ""; }
  }
  return /^data:image\/(png|svg\+xml)[;,]/i.test(raw) ? raw : "";
}

const BY_DEVICE_KEY = "polar.signedInByDevice";
export const markSignedInByDevice = (userId: string) => localStorage.setItem(BY_DEVICE_KEY, userId);
export const forgetSignedInByDevice = () => localStorage.removeItem(BY_DEVICE_KEY);

export async function secondStepFor(b: Pick<AccountBackend, "twoStep">, user: AccountUser): Promise<Authenticator[] | null> {
  if (localStorage.getItem(BY_DEVICE_KEY) === user.id) return null;
  const pending = await b.twoStep.pending();
  return pending.length ? pending : null;
}

export interface AccountSecurity {
  changeEmail(email: string): Promise<void>;
  confirmEmailChange(address: string, to: string, code: string): Promise<boolean>;
  refreshUser(): Promise<void>;
  authenticators(): Promise<Authenticator[]>;
  addAuthenticator(proof?: { id: string; code: string }): Promise<AuthenticatorSetup>;
  confirmAuthenticator(id: string, code: string): Promise<void>;
  cancelAuthenticator(id: string): Promise<void>;
  removeAuthenticators(ids: string[], proof: { id: string; code: string }): Promise<void>;
  passkeysSupported?: boolean;
  passkeys?(): Promise<Passkey[]>;
  addPasskey?(friendlyName?: string): Promise<Passkey>;
  removePasskey?(id: string): Promise<void>;
}

export function accountSecurity(
  b: Pick<AccountBackend, "auth" | "twoStep"> & Partial<Pick<AccountBackend, "passkeys">>,
  onUser: (user: AccountUser) => void,
): AccountSecurity {
  const emit = (u: AccountUser | null) => { if (u) onUser(u); };
  return {
    async changeEmail(email) {
      await b.auth.changeEmail(email.trim().toLowerCase());
      emit(await b.auth.refreshUser().catch(() => null));
    },
    async confirmEmailChange(address, to, code) {
      const u = await b.auth.confirmEmailChange(address.trim().toLowerCase(), tidyCode(code));
      onUser(u);
      return emailChanged(u, to);
    },
    refreshUser: async () => emit(await b.auth.refreshUser()),
    authenticators: () => b.twoStep.list(),
    async addAuthenticator(proof) {
      if (proof) await b.twoStep.verify(proof.id, tidyCode(proof.code));
      return b.twoStep.add();
    },
    confirmAuthenticator: (id, code) => b.twoStep.confirmAdd(id, tidyCode(code)),
    cancelAuthenticator: (id) => b.twoStep.cancelAdd(id),
    removeAuthenticators: (ids, proof) => b.twoStep.remove(ids, { id: proof.id, code: tidyCode(proof.code) }),
    ...(b.passkeys && {
      passkeysSupported: b.passkeys.supported(),
      passkeys: () => b.passkeys!.list(),
      addPasskey: (name?: string) => b.passkeys!.register(name),
      removePasskey: (id: string) => b.passkeys!.remove(id),
    }),
  };
}
