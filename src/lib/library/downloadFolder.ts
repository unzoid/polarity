import { useQuery } from "@tanstack/react-query";
import { queryClient } from "../net/queries";
import { call } from "../platform/bridge";
import { os } from "../platform/device";
import type { DownloadsStorage } from "./downloads";

export type FolderChoice = "dialog" | "volumes" | "none";
export interface DownloadVolume { path: string; label: string; }

export const folderChoice = (o = os): FolderChoice => (o === "ios" ? "none" : o === "android" ? "volumes" : "dialog");

export const useDownloadVolumes = (enabled: boolean) =>
  useQuery({ queryKey: ["downloads", "volumes"], queryFn: () => call<DownloadVolume[]>("downloads_volumes"), enabled, staleTime: 60_000 });

async function updateFolder<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const storage = await call<T>(cmd, args);
  if (storage) await queryClient.invalidateQueries({ queryKey: ["downloads"] });
  return storage;
}

export const pickDownloadFolder = () => updateFolder<DownloadsStorage | null>("downloads_pick_folder");
export const setDownloadFolder = (dir: string | null) => updateFolder<DownloadsStorage>("downloads_set_folder", { dir });
