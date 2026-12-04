import { createListeners } from "../store";
import type { MetaPreview } from "../types";

const listeners = createListeners<[MetaPreview, boolean]>();
export const onLibraryToggle = listeners.subscribe;
export const libraryToggled = listeners.emit;
