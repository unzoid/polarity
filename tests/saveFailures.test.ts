import "./storageStub";
import { afterEach, describe, expect, test } from "bun:test";
import { MutationObserver } from "@tanstack/react-query";
import { api } from "../src/lib/api";
import { onSaveFailure, saveFailureText, storeLocal } from "../src/lib/errors";
import { keys, queryClient, settingsMutation } from "../src/lib/net";

const g = globalThis as { window?: unknown };
const nativeAnswers = (answer: (cmd: string) => unknown) => void (g.window = { __TAURI_INTERNALS__: { invoke: async (cmd: string) => answer(cmd) } });
afterEach(() => { delete g.window; });

describe("save failures are never silent", () => {
  test("save_failed emits failure & invalidates cache; non-save errors stay silent; quota errors report safely", async () => {
    nativeAnswers(() => { throw { code: "save_failed", message: "could not save: not saved: C:\\x\\polar.json couldn't be read (Access is denied.)" }; });
    const heard: string[] = [];
    let off = onSaveFailure((m) => heard.push(m));
    queryClient.setQueryData(keys.library, []);
    await expect(api.toggleLibrary({ id: "tt1", type: "series", name: "X" })).rejects.toMatchObject({ code: "save_failed" });
    off();
    expect(heard).toEqual(["C:\\x\\polar.json couldn't be read (Access is denied.)"]);
    expect(queryClient.getQueryState(keys.library)?.isInvalidated).toBe(true);

    nativeAnswers(() => { throw { code: "network", message: "offline" }; });
    const heard2: string[] = [];
    off = onSaveFailure((m) => heard2.push(m));
    await expect(api.addons()).rejects.toMatchObject({ code: "network" });
    off();
    expect(heard2).toEqual([]);

    expect([saveFailureText("could not save: disk full"), saveFailureText("Couldn't create the downloads folder: denied")]).toEqual(["disk full", "Couldn't create the downloads folder: denied"]);

    const heard3: string[] = [];
    off = onSaveFailure((m) => heard3.push(m));
    expect(storeLocal("k", "v", { setItem: () => { throw new DOMException("The quota has been exceeded.", "QuotaExceededError"); } })).toBe(false);
    expect(storeLocal("k", "v", { setItem: () => {} })).toBe(true);
    off();
    expect(heard3).toEqual(["The quota has been exceeded."]);
  });

  test("settingsMutation keeps save_failed choice in cache but rolls back other errors (re-test 3c)", async () => {
    nativeAnswers((cmd) => { if (cmd === "settings_set") throw { code: "save_failed", message: "could not save: denied" }; return null; });
    queryClient.setQueryData(keys.settings, { theme: "dark", cardSize: "m" });
    const seen: unknown[] = [];
    const unsub = queryClient.getQueryCache().subscribe((e) => {
      if (e.query.queryKey[0] === keys.settings[0] && e.type === "updated") seen.push((e.query.state.data as { cardSize?: string })?.cardSize);
    });
    await new MutationObserver(queryClient, settingsMutation(queryClient)).mutate({ cardSize: "l" } as never).catch(() => {});
    unsub();
    expect(queryClient.getQueryData<{ cardSize: string }>(keys.settings)?.cardSize).toBe("l");
    expect(seen).not.toContain("m");

    nativeAnswers((cmd) => { if (cmd === "settings_set") throw { code: "invalid", message: "no" }; return null; });
    queryClient.setQueryData(keys.settings, { theme: "dark", cardSize: "m" });
    await new MutationObserver(queryClient, settingsMutation(queryClient)).mutate({ cardSize: "l" } as never).catch(() => {});
    expect(queryClient.getQueryData<{ cardSize: string }>(keys.settings)?.cardSize).toBe("m");
  });
});
