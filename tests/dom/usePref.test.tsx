import { afterEach, expect, test } from "bun:test";
import { act } from "react";
import { resetPrefs, setPrefs, usePref } from "../../src/lib/settings/prefs";
import { render } from "./render";

afterEach(() => {
  resetPrefs();
});

test("usePref only re-renders when its own key changes and ignores no-op patches", async () => {
  let renders = 0;
  function Probe() {
    renders++;
    const hideWatched = usePref("hideWatched");
    return <span data-val={String(hideWatched)} />;
  }

  const view = await render(<Probe />);
  expect(renders).toBe(1);

  // Unrelated pref changes must not re-render this component.
  await act(async () => setPrefs({ uiSoundVolume: 0.25 }));
  await act(async () => setPrefs({ loadingDetails: true }));
  expect(renders).toBe(1);

  // No-op update for the watched key must not re-render.
  await act(async () => setPrefs({ hideWatched: false }));
  expect(renders).toBe(1);

  // Actual change re-renders once.
  await act(async () => setPrefs({ hideWatched: true }));
  expect(renders).toBe(2);

  await view.unmount();
});
