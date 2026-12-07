import { expect, spyOn, test } from "bun:test";
import { act, useState } from "react";
import { Img } from "../../src/components/Img";
import { ArtTitle, LogoOrName } from "../../src/components/title/Card";
import { TitleActions } from "../../src/components/title/TitleActions";
import { TitleHeading } from "../../src/components/title/TitleHeading";
import { Button, IconButton } from "../../src/components/ui/Button";
import { ErrorBoundary } from "../../src/components/ui/ErrorBoundary";
import { Switch } from "../../src/components/ui/Switch";
import { renderWithQuery } from "./helpers";
import { byText, click, render } from "./render";

const Broken = (): never => {
  throw new Error("bad data from a source");
};
const failImg = (img: Element | null) => act(async () => void img!.dispatchEvent(new Event("error")));

test("Button, IconButton, and Switch primitives", async () => {
  let clicks = 0;
  const bView = await render(<Button variant="primary" size="sm" className="detail-play" onClick={() => clicks++}>Resume</Button>);
  const b = bView.container.querySelector("button")!;
  expect(b.className).toBe("btn btn-primary btn-sm detail-play");
  expect(b.hasAttribute("aria-busy")).toBe(false);
  await click(b);
  expect(clicks).toBe(1);
  await bView.rerender(<Button busy disabled>Save</Button>);
  expect(bView.container.querySelector("button")!.getAttribute("aria-busy")).toBe("true");
  expect(bView.container.querySelector("button")!.disabled).toBe(true);

  const iconView = await render(<><IconButton label="Close" variant="settings">×</IconButton><IconButton label="More">…</IconButton></>);
  const [close, more] = iconView.container.querySelectorAll("button");
  expect(close.getAttribute("aria-label")).toBe("Close");
  expect(close.className).toBe("t3s-icon-btn");
  expect(more.className).toBe("btn btn-icon");

  function Box() {
    const [on, setOn] = useState(false);
    return <label>Autoplay <Switch checked={on} onChange={setOn} /></label>;
  }
  const sView = await render(<Box />);
  const input = sView.container.querySelector("input")!;
  expect(input.getAttribute("role")).toBe("switch");
  expect(input.checked).toBe(false);
  await click(input);
  expect(input.checked).toBe(true);
  await click(sView.container.querySelector("label"));
  expect(input.checked).toBe(false);
});

test("ErrorBoundary: fallback with action, TV variant, quiet mode, and passthrough", async () => {
  const quiet = spyOn(console, "error").mockImplementation(() => {});
  try {
    let retried = 0;
    const a = await render(<main><p>Navbar</p><ErrorBoundary where="page detail" action={{ label: "Try again", onClick: () => retried++ }}><Broken /></ErrorBoundary></main>);
    expect(a.container.textContent).toContain("Navbar");
    expect(a.container.textContent).toContain("Something went wrong here.");
    await click(byText(a.container, "button", "Try again"));
    expect(retried).toBe(1);
    expect(quiet.mock.calls.some((c) => String(c[0]).includes("[page detail] render failed"))).toBe(true);

    const b = await render(<><ErrorBoundary where="app"><p>Home</p></ErrorBoundary><ErrorBoundary where="tv" variant="tv"><Broken /></ErrorBoundary></>);
    expect(b.container.querySelector("p")!.textContent).toBe("Home");
    expect(b.container.querySelector(".tv-empty")).not.toBeNull();
    expect(byText(b.container, "button", "Reload")).toBeTruthy();

    const c = await render(<main><p>Page</p><ErrorBoundary where="toasts" quiet><Broken /></ErrorBoundary></main>);
    expect(c.container.textContent).toContain("Page");
    expect(c.container.textContent).not.toContain("Something went wrong here.");
    expect(quiet.mock.calls.some((c) => String(c[0]).includes("[toasts] render failed"))).toBe(true);

    const d = await render(<ErrorBoundary where="toasts" quiet><p>Toast</p></ErrorBoundary>);
    expect(d.container.textContent).toContain("Toast");
  } finally {
    quiet.mockRestore();
  }
});

test("Img fallbacks, TitleHeading and Card logos fall back to text on error (#95)", async () => {
  let failed = 0;
  const { container } = await render(<Img src="https://x.test/still.jpg" fallbacks={["https://x.test/backdrop.jpg"]} alt="" onFail={() => failed++} />);
  expect(container.querySelector("img")!.getAttribute("src")).toBe("https://x.test/still.jpg");
  await failImg(container.querySelector("img"));
  expect(container.querySelector("img")!.getAttribute("src")).toBe("https://x.test/backdrop.jpg");
  await failImg(container.querySelector("img"));
  expect(container.querySelector("img")).toBeNull();
  expect(failed).toBe(1);

  const page = await render(<TitleHeading name="Iron Wheel Race" logo="https://x.test/logo.png" look="detail" />);
  expect(page.container.querySelector("h1")!.textContent).toBe("");
  await failImg(page.container.querySelector("img"));
  expect(page.container.querySelector("h1")!.textContent).toBe("Iron Wheel Race");

  const card = await render(<ArtTitle name="Iron Wheel Race" logo="https://x.test/card-logo.png" />);
  expect(card.container.querySelector(".card-art-title")).toBeNull();
  await failImg(card.container.querySelector("img.card-logo"));
  expect(card.container.querySelector("img")).toBeNull();
  expect(card.container.querySelector(".card-art-title")!.textContent).toBe("Iron Wheel Race");

  const tv = await render(<LogoOrName logo="https://x.test/card-logo.png" alt="" logoClass="tv-card-logo" name={<span className="tv-card-name">Iron Wheel Race</span>} />);
  expect(tv.container.querySelector(".tv-card-name")!.textContent).toBe("Iron Wheel Race");
  expect((await render(<ArtTitle name="Iron Wheel Race" />)).container.querySelector(".card-art-title")!.textContent).toBe("Iron Wheel Race");
});

test("TitleActions: while what Play would play is unknown, Play is busy, not just greyed out (re-test N4)", async () => {
  const picker = { play: () => {}, choose: () => {} } as never;
  const { container, rerender } = await renderWithQuery(<TitleActions request={undefined} picker={picker} label="Play" loading />);
  const play = container.querySelector<HTMLButtonElement>(".detail-play")!;
  expect(play.getAttribute("aria-busy")).toBe("true");
  expect(play.title).toBe("Loading…");
  await rerender(<TitleActions request={undefined} picker={picker} label="Play" playTitle="No episodes to play yet" />);
  expect(container.querySelector(".detail-play")!.hasAttribute("aria-busy")).toBe(false);
});

test("Img with keepPreviousKey retains loaded artwork while upgrading src offscreen (zero black flash)", async () => {
  const OriginalImage = globalThis.Image;
  const preloads: { src: string; onload?: () => void; onerror?: () => void }[] = [];
  class MockPreloadImage {
    decoding = "async";
    complete = false;
    naturalWidth = 0;
    onload?: () => void;
    onerror?: () => void;
    private _src = "";
    get src() { return this._src; }
    set src(v: string) {
      this._src = v;
      preloads.push(this);
    }
    decode() { return Promise.resolve(); }
  }
  globalThis.Image = MockPreloadImage as unknown as typeof Image;
  try {
    const view = await render(<Img src="https://metahub.test/tt1.jpg" keepPreviousKey="tt1" alt="" />);
    const img1 = view.container.querySelector("img")!;
    expect(img1.getAttribute("src")).toBe("https://metahub.test/tt1.jpg");
    expect(img1.getAttribute("data-loaded")).toBe("false");

    act(() => { img1.dispatchEvent(new Event("load")); });
    expect(img1.getAttribute("data-loaded")).toBe("true");

    // Upgrade src for the SAME entity (`tt1`): keeps showing metahub at data-loaded="true" while preloading tmdb!
    await view.rerender(<Img src="https://tmdb.test/tt1.jpg" keepPreviousKey="tt1" alt="" />);
    const imgDuring = view.container.querySelector("img")!;
    expect(imgDuring.getAttribute("src")).toBe("https://metahub.test/tt1.jpg");
    expect(imgDuring.getAttribute("data-loaded")).toBe("true");
    expect(preloads.map((p) => p.src)).toEqual(["https://tmdb.test/tt1.jpg"]);

    // Once preloaded & decoded, swaps atomically to tmdb at data-loaded="true"!
    await act(async () => {
      preloads[0].onload?.();
      await Promise.resolve();
    });
    const imgAfter = view.container.querySelector("img")!;
    expect(imgAfter.getAttribute("src")).toBe("https://tmdb.test/tt1.jpg");
    expect(imgAfter.getAttribute("data-loaded")).toBe("true");
  } finally {
    globalThis.Image = OriginalImage;
  }
});
