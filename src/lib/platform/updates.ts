import { getVersion } from "@tauri-apps/api/app";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, Update } from "@tauri-apps/plugin-updater";
import { call } from "./bridge";
import { buildChannel, buildLabel } from "./build";
import { isDesktop } from "./device";

export interface FoundUpdate {
  version: string;
  name: string;
  notes: string;
  download(progress: (got: number, total: number) => void): Promise<void>;
  install(): Promise<void>;
}

export interface AppUpdates {
  canUpdate: boolean;
  version(): Promise<string>;
  check(): Promise<FoundUpdate | null>;
  relaunch(): Promise<void>;
  devFeed(build?: number): Promise<{ update: FoundUpdate; feed: Record<string, unknown> }>;
}

export function updateName(version: string, feed: Record<string, unknown> | undefined): string {
  if (buildChannel !== "dev") return `Polarity ${version}`;
  const builds = Array.isArray(feed?.builds) ? (feed.builds as unknown[]) : [];
  const own = builds.find((b): b is { version: string; commit: string } => {
    const x = b as { version?: unknown; commit?: unknown } | null;
    return !!x && x.version === version && typeof x.commit === "string";
  });
  return buildLabel("dev", version, own?.commit ?? "");
}

const wrap = (found: Update): FoundUpdate => ({
  version: found.version,
  name: updateName(found.version, found.rawJson),
  notes: found.body ?? "",
  async download(progress) {
    let total = 0, got = 0;
    await found.download((e) => {
      if (e.event === "Started") total = e.data.contentLength ?? 0;
      else if (e.event === "Progress") progress((got += e.data.chunkLength), total);
    });
  },
  install: () => found.install(),
});

export const appUpdates: AppUpdates = {
  canUpdate: isDesktop && buildChannel !== "local",
  version: () => getVersion(),
  check: async () => { const found = await check(); return found ? wrap(found) : null; },
  relaunch: () => relaunch(),
  async devFeed(build) {
    const meta = await call<ConstructorParameters<typeof Update>[0]>("dev_build_feed", { build: build ?? null });
    return { update: wrap(new Update(meta)), feed: meta.rawJson };
  },
};
