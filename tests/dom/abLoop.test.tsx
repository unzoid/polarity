import { beforeEach, describe, expect, test } from "bun:test";
import { act } from "react";
import { BookmarksPopover } from "../../src/components/player/BookmarksPopover";
import { MpvMedia, type MediaLike } from "../../src/components/player/mpvMedia";
import { Scrubber } from "../../src/components/player/Scrubber";
import { useAbLoop, type UseAbLoopResult } from "../../src/components/player/useAbLoop";
import {
  addBookmark,
  bookmarksForVideo,
  EMPTY_AB_LOOP,
  resetBookmarksStore,
  type AbLoopState,
  type VideoBookmark,
} from "../../src/lib/playback/bookmarks";
import { click, press, render, typeInput } from "./render";

class FakeMedia extends EventTarget implements MediaLike {
  currentTime = 0;
  paused = true;
  ended = false;
  readyState = 4;
  buffered = { length: 0, start: () => 0, end: () => 0 };
  volume = 1;
  muted = false;
  playbackRate = 1;
  playCalls = 0;
  constructor(readonly duration: number) {
    super();
  }
  async play() {
    this.playCalls++;
    this.paused = false;
    this.ended = false;
  }
  pause() {
    this.paused = true;
  }
  emit(type: string) {
    this.dispatchEvent(new Event(type));
  }
}

const barRect = () =>
  ({ left: 0, top: 0, right: 1000, bottom: 20, width: 1000, height: 20, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;

beforeEach(() => {
  localStorage.clear();
  resetBookmarksStore();
});

describe("useAbLoop hook", () => {
  test("enforces A-B loop on HTML5/MediaLike and resets on videoKey change", async () => {
    const media = new FakeMedia(300);
    media.paused = false;
    const hints: string[] = [];
    let latest!: UseAbLoopResult;

    function Harness({ videoKey }: { videoKey: string }) {
      latest = useAbLoop(media, videoKey, { onHint: (h) => hints.push(h) });
      return <div data-status={latest.statusLabel} />;
    }

    const view = await render(<Harness videoKey="ep-1" />);

    media.currentTime = 30;
    await act(async () => void latest.cycle());
    expect(latest.loop).toEqual({ a: 30, b: null });
    expect(latest.active).toBe(false);
    expect(hints.at(-1)).toBe("Loop start set at 0:30");

    media.currentTime = 45;
    await act(async () => void latest.cycle());
    expect(latest.loop).toEqual({ a: 30, b: 45 });
    expect(latest.active).toBe(true);
    expect(latest.statusLabel).toBe("0:30 - 0:45");
    expect(hints.at(-1)).toBe("Looping 0:30 - 0:45");

    // Below B -> stays put
    media.currentTime = 44.5;
    await act(async () => media.emit("timeupdate"));
    expect(media.currentTime).toBe(44.5);

    // At or past B -> seeks cleanly back to A
    media.currentTime = 45.2;
    await act(async () => media.emit("timeupdate"));
    expect(media.currentTime).toBe(30);

    // Switching episodes resets the loop cleanly
    await view.rerender(<Harness videoKey="ep-2" />);
    expect(latest.loop).toEqual(EMPTY_AB_LOOP);
    expect(latest.active).toBe(false);
    expect(latest.statusLabel).toBe("");

    // Past old B on new episode no longer jumps back
    media.currentTime = 50;
    await act(async () => media.emit("timeupdate"));
    expect(media.currentTime).toBe(50);
  });

  test("seeking past B stays past B while normal playback crossing B loops back to A", async () => {
    const media = new FakeMedia(300);
    media.paused = false;
    let latest!: UseAbLoopResult;

    function Harness() {
      latest = useAbLoop(media, "ep-seek");
      return null;
    }

    await render(<Harness />);
    await act(async () => {
      latest.setA(30);
      latest.setB(45);
    });

    // Normal playback crossing B loops back to A
    media.currentTime = 44.6;
    await act(async () => media.emit("timeupdate"));
    expect(media.currentTime).toBe(44.6);

    media.currentTime = 45.2;
    await act(async () => media.emit("timeupdate"));
    expect(media.currentTime).toBe(30);

    // Seeking past B updates prevT without trapping the user inside A-B
    media.currentTime = 120;
    await act(async () => media.emit("seeked"));
    expect(media.currentTime).toBe(120);

    // Continuing playback past B stays past B
    media.currentTime = 120.5;
    await act(async () => media.emit("timeupdate"));
    expect(media.currentTime).toBe(120.5);

    // Large jump past B before `seeked` fires also does not trap
    media.currentTime = 44.5;
    await act(async () => media.emit("seeked"));
    media.currentTime = 60;
    await act(async () => media.emit("timeupdate"));
    expect(media.currentTime).toBe(60);

    // Seeking back into [A, B) and playing across B resumes looping to A
    media.currentTime = 44.7;
    await act(async () => media.emit("seeked"));
    media.currentTime = 45.1;
    await act(async () => media.emit("timeupdate"));
    expect(media.currentTime).toBe(30);

    // While paused, crossing B does not force a loop-back
    media.paused = true;
    media.currentTime = 44.8;
    await act(async () => media.emit("pause"));
    media.currentTime = 45.1;
    await act(async () => media.emit("timeupdate"));
    expect(media.currentTime).toBe(45.1);

    // When B is at the end of the file, `ended` loops back to A and resumes playback
    await act(async () => {
      latest.setA(290);
      latest.setB(300);
    });
    media.paused = false;
    media.ended = true;
    media.currentTime = 300;
    await act(async () => media.emit("ended"));
    expect(media.currentTime).toBe(290);
    expect(media.playCalls).toBe(1);
  });

  test("syncs native ab-loop-a and ab-loop-b properties on MpvMedia", async () => {
    const mpv = new MpvMedia();
    const calls: Array<{ name: string; value: unknown }> = [];
    mpv.set = ((name: string, value: unknown) => {
      calls.push({ name, value });
      return Promise.resolve();
    }) as typeof mpv.set;

    let latest!: UseAbLoopResult;
    function Harness({ videoKey }: { videoKey: string }) {
      latest = useAbLoop(mpv, videoKey);
      return null;
    }

    const view = await render(<Harness videoKey="movie-1" />);
    // No redundant writes before a loop is set
    expect(calls).toEqual([]);

    await act(async () => void latest.setA(12));
    expect(calls).toEqual([
      { name: "ab-loop-a", value: 12 },
      { name: "ab-loop-b", value: "no" },
    ]);

    calls.length = 0;
    await act(async () => void latest.setB(28));
    expect(calls).toEqual([{ name: "ab-loop-b", value: 28 }]);

    // Switching video clears mpv loop properties
    calls.length = 0;
    await view.rerender(<Harness videoKey="movie-2" />);
    expect(calls).toEqual([
      { name: "ab-loop-a", value: "no" },
      { name: "ab-loop-b", value: "no" },
    ]);
  });
});

describe("BookmarksPopover component", () => {
  test("adds, renames inline, jumps to, deletes bookmarks, and controls A-B loop", async () => {
    const seeks: number[] = [];
    let loop: AbLoopState = EMPTY_AB_LOOP;
    let now = 125;
    let parentKeydowns = 0;

    const props = () => ({
      videoId: "vid-pop",
      currentTime: now,
      getCurrentTime: () => now,
      duration: 600,
      abLoop: loop,
      onSetA: (t?: number) => {
        loop = { a: t ?? now, b: loop.b };
      },
      onSetB: (t?: number) => {
        loop = { a: loop.a, b: t ?? now };
      },
      onClearLoop: () => {
        loop = EMPTY_AB_LOOP;
      },
      onSeek: (t: number) => seeks.push(t),
    });

    const view = await render(
      <div onKeyDown={() => parentKeydowns++}>
        <BookmarksPopover {...props()} />
      </div>,
    );

    expect(view.container.querySelector(".bm-loop-status")?.textContent).toBe("Off");
    expect(view.container.querySelector(".bm-empty")).not.toBeNull();

    // Set A and B via controls
    await click(view.container.querySelectorAll(".bm-loop-btn")[0]);
    now = 160;
    await view.rerender(
      <div onKeyDown={() => parentKeydowns++}>
        <BookmarksPopover {...props()} />
      </div>,
    );
    await click(view.container.querySelectorAll(".bm-loop-btn")[1]);
    await view.rerender(
      <div onKeyDown={() => parentKeydowns++}>
        <BookmarksPopover {...props()} />
      </div>,
    );
    expect(view.container.querySelector(".bm-loop-status")?.textContent).toBe("2:05 - 2:40");
    expect(view.container.querySelector(".bm-loop-status")?.getAttribute("data-active")).toBe("true");

    // Add bookmark at current moment (2:40 = 160s)
    await click(view.container.querySelector(".bm-add-btn"));
    expect(bookmarksForVideo("vid-pop").length).toBe(1);
    expect(view.container.querySelector(".bm-row-time")?.textContent).toBe("2:40");

    // Inline rename: typing/pressing keys must not leak to parent player shortcuts
    await click(view.container.querySelector('button[aria-label="Rename bookmark at 2:40"]'));
    const input = view.container.querySelector<HTMLInputElement>(".bm-rename-input")!;
    expect(input).not.toBeNull();
    await typeInput(input, "Bridge reveal");
    await press(" ", input);
    expect(parentKeydowns).toBe(0);

    // Submit form to save rename
    await act(async () => {
      input.form!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    });
    expect(bookmarksForVideo("vid-pop")[0]?.label).toBe("Bridge reveal");
    expect(view.container.querySelector(".bm-row-label")?.textContent).toBe("Bridge reveal");

    // Jump to bookmark
    await click(view.container.querySelector(".bm-row-jump"));
    expect(seeks).toEqual([160]);

    // Escape cancels rename without modifying saved label
    await click(view.container.querySelector('button[aria-label="Rename bookmark at 2:40"]'));
    const input2 = view.container.querySelector<HTMLInputElement>(".bm-rename-input")!;
    await typeInput(input2, "Discarded");
    await press("Escape", input2);
    expect(bookmarksForVideo("vid-pop")[0]?.label).toBe("Bridge reveal");

    // Delete bookmark
    await click(view.container.querySelector('button[aria-label="Delete bookmark at 2:40"]'));
    expect(bookmarksForVideo("vid-pop").length).toBe(0);
    expect(view.container.querySelector(".bm-empty")).not.toBeNull();

    // Clear loop
    await click(view.container.querySelector(".bm-loop-btn-clear"));
    expect(loop).toEqual(EMPTY_AB_LOOP);
  });
});

describe("Scrubber A-B loop & bookmark markers", () => {
  test("renders A-B range band, A/B ticks, bookmark diamonds, and bookmark hover tooltip", async () => {
    const media = new FakeMedia(1000);
    const bookmarks: VideoBookmark[] = [
      addBookmark("scrubber-vid", 250, "Cold open", 1000)!,
      addBookmark("scrubber-vid", 600, "Finale duel", 2000)!,
    ];

    const view = await render(
      <Scrubber
        media={media}
        abLoop={{ a: 100, b: 300 }}
        bookmarks={bookmarks}
        onSeek={() => {}}
      />,
    );

    const bar = view.container.querySelector<HTMLDivElement>(".scrubber")!;
    bar.getBoundingClientRect = barRect;

    const range = view.container.querySelector<HTMLDivElement>(".scrubber-ab-range")!;
    expect(range).not.toBeNull();
    expect(range.style.left).toBe("10%");
    expect(range.style.width).toBe("20%");

    const tickA = view.container.querySelector<HTMLDivElement>('.scrubber-ab-tick[data-point="a"]')!;
    const tickB = view.container.querySelector<HTMLDivElement>('.scrubber-ab-tick[data-point="b"]')!;
    expect(tickA.style.left).toBe("10%");
    expect(tickB.style.left).toBe("30%");

    const pins = [...view.container.querySelectorAll<HTMLDivElement>(".scrubber-bookmark")];
    expect(pins.length).toBe(2);
    expect(pins[0].style.left).toBe("25%");
    expect(pins[1].style.left).toBe("60%");

    // Hover near bookmark at 250s (clientX=252 on 1000px bar -> 2px away)
    await act(async () => void bar.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, cancelable: true, clientX: 252 })));
    expect(view.container.querySelector(".scrubber-time")?.textContent).toBe("4:12 · Cold open");

    // Hover far away from any bookmark (clientX=800 -> 800s = 13:20)
    await act(async () => void bar.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, cancelable: true, clientX: 800 })));
    // Wait for rAF trailing update if coalesced
    await act(async () => new Promise((r) => setTimeout(r, 25)));
    expect(view.container.querySelector(".scrubber-time")?.textContent).toBe("13:20");
  });

  test("omits loop and bookmark markup when props are not provided (backwards compatible)", async () => {
    const view = await render(<Scrubber media={new FakeMedia(1000)} onSeek={() => {}} />);
    expect(view.container.querySelector(".scrubber-ab-range")).toBeNull();
    expect(view.container.querySelector(".scrubber-pins")).toBeNull();
    expect(view.container.querySelector(".scrubber-bookmark")).toBeNull();
  });
});
