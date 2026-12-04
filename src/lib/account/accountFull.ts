/** Reports once per session when the account hits a storage row limit (`AccountFullToast`). */
import { createListeners } from "../store";
import type { AccountError } from "./backend";

const listeners = createListeners<[AccountError]>();
const told = new Set<string>();

export const onAccountFull = listeners.subscribe;
export const noteAccountFull = (e: AccountError): void => {
  if (!told.has(e.code)) { told.add(e.code); listeners.emit(e); }
};
