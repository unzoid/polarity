import { afterEach, describe, expect, jest, mock, test } from "bun:test";
import { act, useState } from "react";
import { PlayerOsdPill, type PlayerOsdMessage } from "../../src/components/player/PlayerOsdPill";
import { ShortcutsHud } from "../../src/components/player/ShortcutsHud";
import { useSubtitleSyncKeys, type UseSubtitleSyncKeysOptions } from "../../src/components/player/useSubtitleSyncKeys";
import { bind, closeSettings, resetBindings, useSettingsOverlay } from "../../src/lib/settings";
import { advanceTimers, byText, click, press, render, unmountRendered } from "./render";

afterEach(async () => {
  jest.useRealTimers();
  await unmountRendered();
  resetBindings();
  closeSettings();
});

async function dispatchKey(
  key: string,
  init: Partial<KeyboardEventInit> = {},
  target: EventTarget = document.body,
) {
  const e = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
  await act(async () => void target.dispatchEvent(e));
  return e;
}

describe("ShortcutsHud", () => {
  test("renders null when closed and opens immediately with grouped shortcuts and live bindings", async () => {
    const onClose = mock(() => {});
    const { container, rerender } = await render(<ShortcutsHud open={false} onClose={onClose} />);
    expect(container.querySelector('[role="dialog"]')).toBeNull();

    await rerender(<ShortcutsHud open onClose={onClose} />);
    const dialog = container.querySelector('[role="dialog"]');
    expect(dialog).not.toBeNull();
    expect(dialog?.textContent).toContain("Playback & Seeking");
    expect(dialog?.textContent).toContain("Audio & Subtitles");
    expect(dialog?.textContent).toContain("Episodes & Navigation");
    expect(dialog?.textContent).toContain("Window & App");

    // Reflects live remapped bindings immediately when `bind()` updates the store
    const playRow = [...container.querySelectorAll(".shud-row")].find((r) =>
      r.textContent?.includes("Play / pause"),
    );
    expect(playRow?.textContent).toContain("Space");

    await act(async () => {
      bind("playPause", 0, "x");
    });
    expect(playRow?.textContent).toContain("X");
    expect(playRow?.textContent).not.toContain("Space");

    const fsRow = [...container.querySelectorAll(".shud-row")].find((r) =>
      r.textContent?.includes("Fullscreen"),
    );
    await act(async () => {
      bind("fullscreen", 0, "F11");
    });
    expect(fsRow?.textContent).toContain("F11");
  });

  test("dismisses immediately on Escape or ? and restores focus to opener", async () => {
    function Harness() {
      const [open, setOpen] = useState(false);
      return (
        <div>
          <button type="button" id="opener" onClick={() => setOpen(true)}>
            Open
          </button>
          <ShortcutsHud open={open} onClose={() => setOpen(false)} />
        </div>
      );
    }

    const { container } = await render(<Harness />);
    const opener = container.querySelector<HTMLButtonElement>("#opener")!;
    opener.focus();
    expect(document.activeElement).toBe(opener);

    await click(opener);
    expect(container.querySelector('[role="dialog"]')).not.toBeNull();

    // Escape closes and restores focus
    await press("Escape");
    expect(container.querySelector('[role="dialog"]')).toBeNull();
    expect(document.activeElement).toBe(opener);

    // Reopen and close with ?
    await click(opener);
    expect(container.querySelector('[role="dialog"]')).not.toBeNull();
    await dispatchKey("?", { shiftKey: true });
    expect(container.querySelector('[role="dialog"]')).toBeNull();
    expect(document.activeElement).toBe(opener);
  });

  test("Customize Shortcuts button closes overlay and opens Settings -> Controls", async () => {
    const onClose = mock(() => {});
    function Harness() {
      const overlay = useSettingsOverlay();
      return (
        <>
          <ShortcutsHud open onClose={onClose} />
          <div data-testid="settings-state">{overlay.open ? overlay.page : "closed"}</div>
        </>
      );
    }

    const { container } = await render(<Harness />);
    const btn = byText(container, "button", "Customize Shortcuts");
    await click(btn);

    expect(onClose).toHaveBeenCalledTimes(1);
    expect(container.querySelector('[data-testid="settings-state"]')?.textContent).toBe("controls");
  });
});

describe("PlayerOsdPill", () => {
  test("displays message, auto-hides after durationMs, and resets timer on rapid updates", async () => {
    jest.useFakeTimers();
    const onDismiss = mock(() => {});
    const msg1: PlayerOsdMessage = { id: 1, label: "Speed", detail: "1.25x", kind: "speed" };
    const msg2: PlayerOsdMessage = { id: 2, label: "Speed", detail: "1.5x", kind: "speed" };

    const { container, rerender } = await render(
      <PlayerOsdPill message={msg1} durationMs={80} onDismiss={onDismiss} />,
    );

    const pill = () => container.querySelector<HTMLElement>(".pl-osd-pill");
    expect(pill()?.getAttribute("data-visible")).toBe("true");
    expect(pill()?.textContent).toContain("Speed 1.25x");

    // Rapid update before 80ms expires should reset the timer
    await advanceTimers(45, 0);
    await rerender(<PlayerOsdPill message={msg2} durationMs={80} onDismiss={onDismiss} />);
    expect(pill()?.getAttribute("data-visible")).toBe("true");
    expect(pill()?.textContent).toContain("Speed 1.5x");

    // At 45ms after second update, still visible
    await advanceTimers(45, 0);
    expect(pill()?.getAttribute("data-visible")).toBe("true");
    expect(onDismiss).toHaveBeenCalledTimes(0);

    // After full duration expires, hides and calls onDismiss
    await advanceTimers(60, 0);
    expect(onDismiss).toHaveBeenCalledTimes(1);
    expect(pill()?.getAttribute("data-visible")).toBe("false");

    // After exit transition window, unmounts cleanly
    await advanceTimers(200, 0);
    expect(pill()).toBeNull();
  });

  test("renders inline Reset button and invokes action callback on click", async () => {
    const onReset = mock(() => {});
    const msg: PlayerOsdMessage = {
      id: 1,
      label: "Subtitle delay",
      detail: "+0.15s",
      kind: "subDelay",
      action: { label: "Reset", ariaLabel: "Reset subtitle delay", onClick: onReset },
    };

    const { container } = await render(<PlayerOsdPill message={msg} durationMs={1600} />);
    expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("Subtitle delay +0.15s");

    const resetBtn = byText(container, "button", "Reset");
    await click(resetBtn);
    expect(onReset).toHaveBeenCalledTimes(1);
  });
});

describe("useSubtitleSyncKeys", () => {
  function PlayerKeysHarness(props: Partial<UseSubtitleSyncKeysOptions> & { durationMs?: number }) {
    const [speed, setSpeed] = useState(props.speed ?? 1);
    const [subDelay, setSubDelay] = useState(props.subDelay ?? 0);
    const { osd } = useSubtitleSyncKeys({
      enabled: props.enabled ?? true,
      speed,
      onSpeedChange: (next) => {
        setSpeed(next);
        props.onSpeedChange?.(next);
      },
      subDelay,
      onSubDelayChange: (next) => {
        setSubDelay(next);
        props.onSubDelayChange?.(next);
      },
      duration: props.duration ?? 2900,
      onSeek: props.onSeek,
      onToggleShortcuts: props.onToggleShortcuts,
      onNextEpisode: props.onNextEpisode,
      onPrevEpisode: props.onPrevEpisode,
      onNextChapter: props.onNextChapter,
      onPrevChapter: props.onPrevChapter,
      tvMode: props.tvMode ?? false,
    });

    return (
      <div>
        <input id="search-input" type="text" />
        <div data-testid="speed">{speed}</div>
        <div data-testid="delay">{subDelay}</div>
        <PlayerOsdPill message={osd} durationMs={props.durationMs ?? 1600} />
      </div>
    );
  }

  test("handles speed steps, Backspace reset, subtitle sync + Reset pill, 0-9 seek, and navigation hotkeys", async () => {
    const onSpeedChange = mock((_: number) => {});
    const onSubDelayChange = mock((_: number) => {});
    const onSeek = mock((_: number) => {});
    const onToggleShortcuts = mock(() => {});
    const onNextEpisode = mock(() => {});
    const onPrevEpisode = mock(() => {});
    const onNextChapter = mock(() => {});
    const onPrevChapter = mock(() => {});

    const { container } = await render(
      <PlayerKeysHarness
        onSpeedChange={onSpeedChange}
        onSubDelayChange={onSubDelayChange}
        onSeek={onSeek}
        onToggleShortcuts={onToggleShortcuts}
        onNextEpisode={onNextEpisode}
        onPrevEpisode={onPrevEpisode}
        onNextChapter={onNextChapter}
        onPrevChapter={onPrevChapter}
      />,
    );

    // ] steps speed up to 1.25x, [ steps back down to 1x
    await dispatchKey("]");
    expect(onSpeedChange).toHaveBeenLastCalledWith(1.25);
    expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("Speed 1.25x");

    await dispatchKey("]");
    expect(onSpeedChange).toHaveBeenLastCalledWith(1.5);
    expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("Speed 1.5x");

    // Backspace resets to 1x when speed !== 1
    await dispatchKey("Backspace");
    expect(onSpeedChange).toHaveBeenLastCalledWith(1);
    expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("Speed 1x");

    // Backspace at 1x does nothing
    const speedCallsBefore = onSpeedChange.mock.calls.length;
    await dispatchKey("Backspace");
    expect(onSpeedChange).toHaveBeenCalledTimes(speedCallsBefore);

    // h / g nudge subtitle delay by ±0.05s without float drift and show clickable Reset
    await dispatchKey("h");
    await dispatchKey("h");
    await dispatchKey("h");
    expect(onSubDelayChange).toHaveBeenLastCalledWith(0.15);
    expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("Subtitle delay +0.15s");

    const resetBtn = byText(container, "button", "Reset");
    await click(resetBtn);
    expect(onSubDelayChange).toHaveBeenLastCalledWith(0);
    expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("Subtitle delay 0.00s");
    expect(container.querySelector(".pl-osd-action")).toBeNull();

    // g shifts negative
    await dispatchKey("g");
    expect(onSubDelayChange).toHaveBeenLastCalledWith(-0.05);
    expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("Subtitle delay -0.05s");

    // 5 seeks to 50% of 2900s = 1450s (24:10)
    await dispatchKey("5");
    expect(onSeek).toHaveBeenLastCalledWith(1450);
    expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("50% · 24:10");

    // 0 seeks to 0:00
    await dispatchKey("0");
    expect(onSeek).toHaveBeenLastCalledWith(0);
    expect(container.querySelector(".pl-osd-pill")?.textContent).toContain("0% · 0:00");

    // ?, Shift+N, Shift+P, PageUp, PageDown
    await dispatchKey("?", { shiftKey: true });
    expect(onToggleShortcuts).toHaveBeenCalledTimes(1);
    await dispatchKey("N", { shiftKey: true });
    expect(onNextEpisode).toHaveBeenCalledTimes(1);
    await dispatchKey("P", { shiftKey: true });
    expect(onPrevEpisode).toHaveBeenCalledTimes(1);
    await dispatchKey("PageUp");
    expect(onPrevChapter).toHaveBeenCalledTimes(1);
    await dispatchKey("PageDown");
    expect(onNextChapter).toHaveBeenCalledTimes(1);
  });

  test("ignores keystrokes inside inputs, with Ctrl/Alt/Meta modifiers, and in TV mode for Backspace", async () => {
    const onSpeedChange = mock((_: number) => {});
    const onSubDelayChange = mock((_: number) => {});
    const onSeek = mock((_: number) => {});

    const { container } = await render(
      <PlayerKeysHarness
        speed={1.5}
        tvMode
        onSpeedChange={onSpeedChange}
        onSubDelayChange={onSubDelayChange}
        onSeek={onSeek}
      />,
    );

    const input = container.querySelector<HTMLInputElement>("#search-input")!;
    input.focus();

    // Typing inside input is completely ignored
    await dispatchKey("h", {}, input);
    await dispatchKey("]", {}, input);
    await dispatchKey("5", {}, input);
    expect(onSubDelayChange).not.toHaveBeenCalled();
    expect(onSpeedChange).not.toHaveBeenCalled();
    expect(onSeek).not.toHaveBeenCalled();

    // Modifiers on document.body are ignored
    input.blur();
    await dispatchKey("h", { ctrlKey: true });
    await dispatchKey("g", { altKey: true });
    await dispatchKey("]", { metaKey: true });
    await dispatchKey("5", { ctrlKey: true });
    expect(onSubDelayChange).not.toHaveBeenCalled();
    expect(onSpeedChange).not.toHaveBeenCalled();
    expect(onSeek).not.toHaveBeenCalled();

    // Backspace is ignored in TV mode even when speed !== 1
    await dispatchKey("Backspace");
    expect(onSpeedChange).not.toHaveBeenCalled();
  });

  test("toggles ShortcutsHud cleanly with ? without double-toggling, respects custom rebinds, and ignores 0-9 when duration is 0", async () => {
    const onSubDelayChange = mock((_: number) => {});
    const onSeek = mock((_: number) => {});

    function IntegratedHarness() {
      const [open, setOpen] = useState(false);
      useSubtitleSyncKeys({
        speed: 1,
        subDelay: 0,
        duration: 0,
        onSubDelayChange,
        onSeek,
        onToggleShortcuts: () => setOpen((v) => !v),
      });
      return <ShortcutsHud open={open} onClose={() => setOpen(false)} />;
    }

    const { container } = await render(<IntegratedHarness />);
    expect(container.querySelector('[role="dialog"]')).toBeNull();

    // First ? opens ShortcutsHud
    await dispatchKey("?", { shiftKey: true });
    expect(container.querySelector('[role="dialog"]')).not.toBeNull();

    // Second ? closes ShortcutsHud cleanly (capture listener stops bubbling to hook)
    await dispatchKey("?", { shiftKey: true });
    expect(container.querySelector('[role="dialog"]')).toBeNull();

    // Digit keys do nothing when duration is 0
    await dispatchKey("5");
    expect(onSeek).not.toHaveBeenCalled();

    // Custom player binding on 'g' takes precedence over built-in subtitle nudge
    await act(async () => {
      bind("playPause", 0, "g");
    });
    await dispatchKey("g");
    expect(onSubDelayChange).not.toHaveBeenCalled();
  });
});
