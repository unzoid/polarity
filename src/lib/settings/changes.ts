import { createListeners } from "../store";

/** Raised whenever synced profile settings, shortcuts, or addons change. */
const listeners = createListeners();
export const onSettingsChange = listeners.subscribe;
export const settingsChanged = listeners.emit;
