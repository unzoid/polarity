import { createContext, useContext } from "react";

/**
 * Whether a title sheet has finished coming in (TitleSheet.tsx). Until then a title builds only what shows at its
 * top; the tab's content (episodes, More Like This: most of the page) comes after. Laid out together, an iPhone's
 * web view took ~90 ms over the page, mid-motion, and held every animation on screen for those frames.
 */
export const SheetSettled = createContext(true);

export const useSheetSettled = () => useContext(SheetSettled);
