import { useCallback, useMemo, useRef } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { setDisplayLanguage } from "../i18n";
import { getPrefs, setPrefs, usePref } from "./prefs";
import { useSettings, useUpdateSettings } from "../net/queries";
import { patchFor, readSetting, settingDef, type SettingDef, type Value } from "./schema";
import type { EpisodeLayout } from "../types";

/**
 * One schema setting's value and its setter, for desktop and TV alike: saves to the setting's
 * store and marks what it makes stale. `value` is undefined until synced settings have loaded.
 */
export function useSetting(id: string): { def: SettingDef; value: Value | undefined; set: (v: Value) => void } {
  const def = settingDef(id);
  const qc = useQueryClient();
  const { data } = useSettings();
  const update = useUpdateSettings();
  const prefKey = def.bind?.store === "prefs" ? def.bind.key : undefined;
  // Subscribe only to this setting's pref key so toggling one pref never re-renders every other setting row.
  const prefValue = usePref(prefKey);
  const value =
    def.bind?.store === "prefs"
      ? (prefValue as Value | undefined)
      : data
        ? readSetting(def, data, getPrefs())
        : undefined;

  const updateRef = useRef(update.mutate);
  updateRef.current = update.mutate;
  const set = useCallback(
    (v: Value) => {
      const stale = () => def.invalidates?.forEach((queryKey) => qc.invalidateQueries({ queryKey }));
      const patch = patchFor(def, v);
      if (patch.prefs) {
        setPrefs(patch.prefs);
        stale();
      } else if (patch.settings) {
        if (patch.settings.displayLanguage !== undefined) {
          void setDisplayLanguage(String(patch.settings.displayLanguage));
        }
        updateRef.current(patch.settings, { onSuccess: stale });
      }
    },
    [def, qc],
  );
  return useMemo(() => ({ def, value, set }), [def, value, set]);
}

/**
 * Episodes side by side or as a list (#226): one choice for the title pages and the player, so switching it in one
 * place switches it everywhere, and it's remembered.
 */
export function useEpisodeLayout(): [EpisodeLayout, (layout: EpisodeLayout) => void] {
  const { data } = useSettings();
  const update = useUpdateSettings();
  const updateRef = useRef(update.mutate);
  updateRef.current = update.mutate;
  const value: EpisodeLayout = data?.episodeLayout === "list" ? "list" : data?.episodeLayout === "grid" ? "grid" : "row";
  const setLayout = useCallback((episodeLayout: EpisodeLayout) => updateRef.current({ episodeLayout }), []);
  return [value, setLayout];
}
