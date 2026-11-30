import { describe, expect, test } from "bun:test";
import { act } from "react";
import { Scrubber } from "../../src/components/player/Scrubber";
import type { MediaLike } from "../../src/components/player/mpvMedia";
import type { LivePreviewProvider, LivePreviewState } from "../../src/lib/playback";
import { render } from "./render";

class FakeMedia extends EventTarget implements MediaLike {
  currentTime = 0;
  readonly duration: number;
  paused = true;
  ended = false;
  readyState = 4;
  buffered = { length: 0, start: () => 0, end: () => 0 };
  volume = 1;
  muted = false;
  playbackRate = 1;
  constructor(duration: number) {
    super();
    this.duration = duration;
  }
  async play() {
    this.paused = false;
  }
  pause() {
    this.paused = true;
  }
}

function mockLiveProvider() {
  let state: LivePreviewState = { frame: null, loading: false, unavailable: false };
  const listeners = new Set<(s: LivePreviewState) => void>();
  const requests: { t: number; scrubbing: boolean }[] = [];
  let cancels = 0;

  const provider: LivePreviewProvider & {
    push: (next: LivePreviewState) => void;
    requests: { t: number; scrubbing: boolean }[];
    cancels: () => number;
  } = {
    request(t, scrubbing) {
      requests.push({ t, scrubbing });
    },
    cancel() {
      cancels += 1;
    },
    getState: () => state,
    subscribe(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
    push(next) {
      state = next;
      for (const l of listeners) l(state);
    },
    requests,
    cancels: () => cancels,
  };
  return provider;
}

describe("Scrubber keyless live preview integration", () => {
  test("requests live thumbnails on hover, renders frame with aspect ratio, and collapses when unavailable", async () => {
    const media = new FakeMedia(1000);
    const live = mockLiveProvider();

    const view = await render(<Scrubber media={media} livePreview={live} onSeek={() => {}} />);
    const bar = view.container.querySelector<HTMLDivElement>(".scrubber")!;
    bar.getBoundingClientRect = () =>
      ({
        left: 0,
        top: 0,
        right: 1000,
        bottom: 20,
        width: 1000,
        height: 20,
        x: 0,
        y: 0,
        toJSON: () => ({}),
      }) as DOMRect;

    const tip = view.container.querySelector<HTMLDivElement>(".scrubber-tip")!;
    expect(tip.dataset.preview).toBe("true");
    const box = view.container.querySelector<HTMLDivElement>(".scrubber-preview")!;
    expect(box.dataset.live).toBe("true");

    await act(async () => {
      bar.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, cancelable: true, clientX: 250 }));
    });
    expect(live.requests).toEqual([{ t: 250, scrubbing: false }]);

    // Deliver a 2.39:1 scope frame (320x134): preview height scales to 240 * 134 / 320 = 101px.
    await act(async () => {
      live.push({
        frame: { dataUrl: "data:image/jpeg;base64,SCOPE", width: 320, height: 134, pts: 250, bucket: 50 },
        loading: false,
        unavailable: false,
      });
    });

    const img = view.container.querySelector<HTMLImageElement>(".scrubber-live-img")!;
    expect(img.src).toBe("data:image/jpeg;base64,SCOPE");
    expect(box.style.height).toBe("101px");
    expect(box.dataset.hasFrame).toBe("true");

    // Pointer leave cancels pending hover work (React synthesizes onPointerLeave from pointerout).
    await act(async () => {
      bar.dispatchEvent(new PointerEvent("pointerout", { bubbles: true }));
    });
    expect(live.cancels()).toBe(1);

    // Marking unavailable collapses the preview container cleanly back to a time-only pill.
    await act(async () => {
      live.push({ frame: null, loading: false, unavailable: true });
    });
    expect(tip.dataset.preview).toBe("false");
    expect(view.container.querySelector(".scrubber-preview")).toBeNull();
  });

  test("Seekr previews take precedence over livePreview", async () => {
    const media = new FakeMedia(1000);
    const live = mockLiveProvider();

    const view = await render(
      <Scrubber
        media={media}
        previews={{
          sourceDurationMs: 1000_000,
          cues: [{ startMs: 0, endMs: 10_000, sheet: "https://media.example.com/sheet.jpg", x: 0, y: 0, w: 160, h: 90 }],
        }}
        livePreview={live}
        onSeek={() => {}}
      />,
    );
    const bar = view.container.querySelector<HTMLDivElement>(".scrubber")!;
    bar.getBoundingClientRect = () =>
      ({ left: 0, top: 0, right: 1000, bottom: 20, width: 1000, height: 20, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;

    await act(async () => {
      bar.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, cancelable: true, clientX: 500 }));
    });

    expect(live.requests).toEqual([]);
    expect(view.container.querySelector(".scrubber-tile")).not.toBeNull();
    expect(view.container.querySelector(".scrubber-live-img")).toBeNull();
  });
});
