import { afterEach, expect, test } from "bun:test";
import { createSpring, springSet, springTo, stepSpring, type GlassSceneOptions, type Shape, type SurfaceOptions } from "@glass-sdk/liquid-glass";
import { act, useRef } from "react";
import { NavSearch } from "../../src/desk/Nav";
import { clearSearchPivot, setSearchPhase, setSearchText } from "../../src/lib/catalog";
import { keys } from "../../src/lib/net";
import { fakeGlassForTests, useElementGlass, type ElementGlassOptions } from "../../src/lib/ui";
import { renderWithQuery } from "./helpers";
import { click, press, render, tick, typeInput, unmountRendered } from "./render";

type Surface = { el: HTMLElement; options: SurfaceOptions[]; shapes: Shape[][]; removed: boolean };
type Call = {
  made: GlassSceneOptions;
  configured: unknown[];
  surfaces: Surface[];
  destroyed: boolean;
  requested: number;
  animations: Set<(now: number, dt: number) => boolean>;
};

const BAR = { width: 300, height: 38 };

/** A stand-in renderer that records what the hooks ask of it; it arrives once `arrived` settles. */
function fakeGlass(arrived: Promise<unknown> = Promise.resolve()) {
  const scenes: Call[] = [];
  const restore = fakeGlassForTests(async () => (await arrived, {
    createSpring, springSet, springTo, stepSpring,
    createGlassScene: ((made: GlassSceneOptions = {}) => {
      const call: Call = { made, configured: [], surfaces: [], destroyed: false, requested: 0, animations: new Set() };
      scenes.push(call);
      return {
        reducedMotion: false,
        configure: (o: unknown) => void call.configured.push(o),
        destroy: () => void (call.destroyed = true),
        requestFrame: () => void call.requested++,
        animate: (cb: (now: number, dt: number) => boolean) => (call.animations.add(cb), () => void call.animations.delete(cb)),
        addSurface: (el: HTMLElement, options: SurfaceOptions = {}) => {
          const s: Surface = { el, options: [options], shapes: [], removed: false };
          call.surfaces.push(s);
          return {
            size: BAR,
            setShapes: (shapes: Shape[]) => void s.shapes.push(shapes),
            update: (o: SurfaceOptions) => void s.options.push(o),
            remove: () => void (s.removed = true),
          };
        },
      };
    }) as never,
  }));
  return { scenes, restore };
}

/** Runs the scene's frame loop `n` frames at 60 Hz, or until nothing is moving. */
function frames(scene: Call, n = 600) {
  for (let i = 0; i < n; i++) {
    let moving = false;
    for (const cb of [...scene.animations]) moving = cb(i / 60, 1 / 60) || moving;
    if (!moving) return;
  }
}

const body = (s: Surface) => {
  const [shape] = s.shapes.at(-1)!;
  expect(shape.role).toBe("body");
  return shape;
};

let restoreGlass: (() => void) | null = null;
afterEach(async () => {
  await unmountRendered();
  restoreGlass?.();
  restoreGlass = null;
  act(() => {
    setSearchText("");
    clearSearchPivot();
    setSearchPhase("idle");
  });
  delete document.documentElement.dataset.scheme;
});

const bar = (props: { onSearch?: boolean; suspended?: boolean }) => (
  <main className="dk-main">
    <NavSearch onSearch={props.onSearch ?? false} suspended={props.suspended} />
  </main>
);

async function mountSearch(props: { onSearch?: boolean; suspended?: boolean } = {}) {
  const view = await renderWithQuery(bar(props), { router: true, seed: [[keys.settings, { colorScheme: "dark" }]] });
  const wrap = view.container.querySelector<HTMLElement>(".dk-nav-search")!;
  const inner = wrap.querySelector<HTMLElement>(".dk-nav-search-inner")!;
  const btn = wrap.querySelector<HTMLElement>(".dk-nav-search-btn")!;
  const input = wrap.querySelector("input")!;
  Object.defineProperties(wrap, { offsetWidth: { value: BAR.width }, offsetHeight: { value: BAR.height } });
  Object.defineProperty(btn, "offsetWidth", { value: 40 });
  const inline = () => [inner.style.clipPath, btn.style.transform, input.style.opacity];
  return { ...view, main: view.container.querySelector(".dk-main")!, wrap, inner, btn, input, inline };
}

const settle = () => tick(0);

test("the bar keeps its controls in .dk-nav-search-inner and marks foreground children outside the glass capture", async () => {
  const { wrap, inner } = await mountSearch({ onSearch: true });
  expect(inner.hasAttribute("data-lg-ignore")).toBe(true);
  expect([...inner.children].map((c) => c.className || c.tagName)).toEqual(["dk-nav-search-btn", "INPUT", "dk-nav-search-clear"]);
  expect(wrap.querySelector(".dk-search-beam")).toBeNull();

  await typeInput(wrap.querySelector("input")!, "slow burn heist");
  act(() => setSearchPhase("searching"));
  expect(wrap.dataset.phase).toBe("searching");
  const beam = wrap.querySelector(":scope > .dk-search-beam")!;
  expect(beam.hasAttribute("data-lg-ignore")).toBe(true);

  act(() => setSearchPhase("settled", true));
  expect(wrap.dataset.phase).toBe("settled");
  expect(wrap.querySelector(".dk-search-beam")).toBeNull();
  const ring = wrap.querySelector(":scope > .dk-search-done-ring")!;
  expect(ring.hasAttribute("data-lg-ignore")).toBe(true);
  expect(wrap.querySelector(":scope > .dk-nav-search-inner")).toBe(inner);
});

test("without usable glass the bar keeps its CSS look and search still works", async () => {
  const { wrap, inline } = await mountSearch();
  expect(wrap.hasAttribute("data-open")).toBe(false);

  await click(wrap.querySelector(".dk-nav-search-btn"));
  await settle();
  expect(wrap.hasAttribute("data-open")).toBe(true);
  expect([wrap.hasAttribute("data-glass"), wrap.hasAttribute("data-glass-pending")]).toEqual([false, false]);
  expect(inline()).toEqual(["", "", ""]);

  await typeInput(wrap.querySelector("input")!, "quiet space drama");
  act(() => setSearchPhase("searching"));
  expect(wrap.querySelector(".dk-search-beam")).not.toBeNull();
  act(() => setSearchPhase("settled", true));
  expect(wrap.querySelector(".dk-search-done-ring")).not.toBeNull();

  const clear = wrap.querySelector<HTMLElement>(".dk-nav-search-clear")!;
  expect(clear.hasAttribute("data-visible")).toBe(true);
  await click(clear);
  expect(wrap.querySelector("input")!.value).toBe("");
  expect(wrap.hasAttribute("data-open")).toBe(false);
});

test("opening grows clear-tinted regular specular glass over .dk-main out of the button, in one scene that follows the theme", async () => {
  let arrive!: () => void;
  const glass = fakeGlass(new Promise<void>((r) => (arrive = r)));
  restoreGlass = glass.restore;
  document.documentElement.dataset.scheme = "dark";
  const { main, wrap, btn, inline } = await mountSearch();
  await settle();
  expect(glass.scenes).toHaveLength(0);

  await click(btn);
  expect([wrap.hasAttribute("data-glass-pending"), wrap.hasAttribute("data-glass")]).toEqual([true, false]);
  expect(inline()).toEqual(["inset(0 0 0 260px round 999px)", "translateX(260px)", "0"]);

  await act(async () => arrive());
  await settle();
  expect(glass.scenes).toHaveLength(1);
  const [scene] = glass.scenes;
  expect(scene.made.root).toBe(main);
  expect(scene.made.appearance).toBe("dark");
  expect(scene.made.tintAmount).toBe("clear");
  const [surface] = scene.surfaces;
  expect(surface.el).toBe(wrap);
  expect(surface.options[0]).toEqual({ radius: "capsule", material: "regular", adaptive: true, specular: true });
  expect([wrap.hasAttribute("data-glass"), wrap.hasAttribute("data-glass-pending")]).toEqual([true, false]);
  expect(body(surface)).toMatchObject({ rect: { x: 260, y: 0, width: 40, height: 38 }, radii: [19, 19, 19, 19], alpha: 0 });

  frames(scene, 6);
  const mid = body(surface);
  expect(mid.rect.width).toBeGreaterThan(40);
  expect(mid.rect.width).toBeLessThan(300);
  expect(mid.rect.x + mid.rect.width).toBe(300);
  expect(mid.alpha).toBeGreaterThan(0);

  frames(scene);
  expect(body(surface)).toMatchObject({ rect: { x: 0, width: 300 }, alpha: 1 });
  expect(inline()).toEqual(["inset(0 0 0 0px round 999px)", "translateX(0px)", "1"]);
  expect(glass.scenes).toHaveLength(1);

  document.documentElement.dataset.scheme = "light";
  await settle();
  expect(glass.scenes).toHaveLength(1);
  expect(scene.configured.at(-1)).toMatchObject({ appearance: "light" });
});

test("closing shrinks the glass back into the button before the scene goes, and reopening mid-close turns the same scene round", async () => {
  const glass = fakeGlass();
  restoreGlass = glass.restore;
  const { wrap, btn, input, inline } = await mountSearch();
  await click(btn);
  await settle();
  const [scene] = glass.scenes;
  const [surface] = scene.surfaces;
  frames(scene);
  expect(body(surface).rect.width).toBe(300);

  await press("Escape", input);
  expect(wrap.hasAttribute("data-open")).toBe(false);
  expect(scene.requested).toBeGreaterThan(0);
  frames(scene, 5);
  const closing = body(surface).rect.width;
  expect(closing).toBeLessThan(300);
  expect(closing).toBeGreaterThan(40);
  expect([scene.destroyed, wrap.hasAttribute("data-glass")]).toEqual([false, true]);

  await click(btn);
  expect(wrap.hasAttribute("data-open")).toBe(true);
  frames(scene, 4);
  expect(body(surface).rect.width).toBeGreaterThan(closing);
  frames(scene);
  expect(body(surface).rect.width).toBe(300);
  expect([glass.scenes.length, scene.destroyed]).toEqual([1, false]);

  await press("Escape", input);
  const seen: number[] = [];
  while (scene.animations.size) {
    frames(scene, 1);
    seen.push(body(surface).rect.width);
  }
  expect(seen.at(-1)).toBe(40);
  expect(body(surface).alpha).toBe(0);
  expect([scene.destroyed, surface.removed]).toEqual([true, true]);
  expect([wrap.hasAttribute("data-glass"), wrap.hasAttribute("data-glass-pending")]).toEqual([false, false]);
  expect(inline()).toEqual(["", "", ""]);
  expect(glass.scenes).toHaveLength(1);
});

test("suspending tears the glass down at once, and it comes back fully open over a bar that stayed open", async () => {
  const glass = fakeGlass();
  restoreGlass = glass.restore;
  const { wrap, inline, rerender } = await mountSearch({ onSearch: true });
  await settle();
  const [scene] = glass.scenes;
  expect(body(scene.surfaces[0])).toMatchObject({ rect: { x: 0, width: 300 }, alpha: 1 });
  expect(inline()).toEqual(["inset(0 0 0 0px round 999px)", "translateX(0px)", "1"]);

  await rerender(bar({ onSearch: true, suspended: true }));
  expect([scene.destroyed, scene.surfaces[0].removed]).toEqual([true, true]);
  expect([wrap.hasAttribute("data-glass"), wrap.hasAttribute("data-glass-pending")]).toEqual([false, false]);
  expect(inline()).toEqual(["", "", ""]);

  await rerender(bar({ onSearch: true }));
  await settle();
  expect(glass.scenes).toHaveLength(2);
  expect(body(glass.scenes[1].surfaces[0])).toMatchObject({ rect: { x: 0, width: 300 }, alpha: 1 });
  expect(wrap.hasAttribute("data-glass")).toBe(true);
});

function Glassy(props: Omit<ElementGlassOptions, "root"> & { root?: HTMLElement }) {
  const el = useRef<HTMLDivElement>(null);
  const { root, ...options } = props;
  useElementGlass(el, { ...options, root: root ? () => root : undefined });
  return <div ref={el} className="glassy" />;
}

test("useElementGlass makes one scene, updates it in place and tears it down when switched off or unmounted", async () => {
  const glass = fakeGlass();
  restoreGlass = glass.restore;
  const root = document.createElement("main");
  document.body.append(root);

  const { container, rerender, unmount } = await render(<Glassy active={false} appearance="dark" radius="capsule" root={root} />);
  await settle();
  const el = container.querySelector<HTMLElement>(".glassy")!;
  expect(glass.scenes).toHaveLength(0);
  expect(el.hasAttribute("data-glass")).toBe(false);

  await rerender(<Glassy active appearance="dark" radius="capsule" root={root} />);
  await settle();
  expect(glass.scenes).toHaveLength(1);
  const [scene] = glass.scenes;
  expect(scene.made.root).toBe(root);
  expect(scene.made.appearance).toBe("dark");
  expect(scene.surfaces[0].options[0]).toEqual({ radius: "capsule" });
  expect(el.hasAttribute("data-glass")).toBe(true);

  await rerender(<Glassy active appearance="light" radius="capsule" root={root} />);
  expect(scene.configured.at(-1)).toMatchObject({ appearance: "light" });
  await rerender(<Glassy active appearance="light" radius={[8, 8, 8, 8]} floating root={root} />);
  expect(scene.surfaces[0].options.at(-1)).toEqual({ radius: [8, 8, 8, 8], floating: true });
  expect(glass.scenes).toHaveLength(1);

  await rerender(<Glassy active={false} appearance="light" radius="capsule" root={root} />);
  expect([scene.destroyed, scene.surfaces[0].removed, el.hasAttribute("data-glass")]).toEqual([true, true, false]);

  await rerender(<Glassy active appearance="light" radius="capsule" root={root} />);
  await settle();
  expect(glass.scenes).toHaveLength(2);
  expect(glass.scenes[1].made.appearance).toBe("light");
  await unmount();
  expect([glass.scenes[1].destroyed, glass.scenes[1].surfaces[0].removed, el.hasAttribute("data-glass")]).toEqual([true, true, false]);
  root.remove();
});

test("useElementGlass never loads the renderer when it is switched off before it arrives", async () => {
  let arrive!: () => void;
  const glass = fakeGlass(new Promise<void>((r) => (arrive = r)));
  restoreGlass = glass.restore;
  const { container, rerender } = await render(<Glassy active appearance="dark" />);
  await rerender(<Glassy active={false} appearance="dark" />);
  arrive();
  await settle();
  expect(glass.scenes).toHaveLength(0);
  expect(container.querySelector(".glassy")!.hasAttribute("data-glass")).toBe(false);
});
