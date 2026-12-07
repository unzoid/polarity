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

const bar = (props: { onSearch?: boolean }) => (
  <main className="dk-main">
    <NavSearch onSearch={props.onSearch ?? false} />
  </main>
);

async function mountSearch(props: { onSearch?: boolean } = {}) {
  const view = await renderWithQuery(bar(props), { router: true, seed: [[keys.settings, { colorScheme: "dark" }]] });
  const wrap = view.container.querySelector<HTMLElement>(".dk-nav-search")!;
  const btn = wrap.querySelector<HTMLElement>(".dk-nav-search-btn")!;
  const input = wrap.querySelector("input")!;
  return { ...view, main: view.container.querySelector(".dk-main")!, wrap, btn, input };
}

const settle = () => tick(0);

test("NavSearch renders the classic CSS expanding bar without Liquid Glass and handles open, phases, Escape, and clear", async () => {
  const glass = fakeGlass();
  restoreGlass = glass.restore;
  const { wrap, btn, input } = await mountSearch();
  expect(wrap.hasAttribute("data-open")).toBe(false);
  expect(wrap.querySelector(".dk-nav-search-inner")).toBeNull();
  expect([...wrap.children].map((c) => c.className || c.tagName)).toEqual(["dk-nav-search-btn", "INPUT", "dk-nav-search-clear"]);

  await click(btn);
  await settle();
  expect(wrap.hasAttribute("data-open")).toBe(true);
  expect(glass.scenes).toHaveLength(0);
  expect([wrap.hasAttribute("data-glass"), wrap.hasAttribute("data-glass-pending")]).toEqual([false, false]);

  await typeInput(input, "quiet space drama");
  act(() => setSearchPhase("searching"));
  expect(wrap.dataset.phase).toBe("searching");
  const beamEl = wrap.querySelector(".dk-search-beam");
  expect(beamEl).not.toBeNull();

  // Beam stays mounted across searching -> settled so its glide animation never resets & opacity fades smoothly.
  act(() => setSearchPhase("settled", true));
  expect(wrap.dataset.phase).toBe("settled");
  expect(wrap.querySelector(".dk-search-beam")).toBe(beamEl);
  const ring = wrap.querySelector(".dk-search-done-ring");
  expect(ring !== null).toBe(true);
  act(() => { ring!.dispatchEvent(new Event("animationend", { bubbles: true })); });
  expect(wrap.querySelector(".dk-search-done-ring") === null).toBe(true);

  // Remounting NavSearch while already settled must NEVER randomly replay the done-ring.
  const remount = await mountSearch({ onSearch: true });
  expect(remount.wrap.dataset.phase).toBe("settled");
  expect(remount.wrap.querySelector(".dk-search-done-ring") === null).toBe(true);
  await remount.unmount();

  // First Escape clears the query while keeping the bar open; clicking clear closes it.
  await press("Escape", input);
  expect(input.value).toBe("");

  await typeInput(input, "slow burn heist");
  const clear = wrap.querySelector<HTMLElement>(".dk-nav-search-clear")!;
  expect(clear.hasAttribute("data-visible")).toBe(true);
  await click(clear);
  expect(input.value).toBe("");
  expect(wrap.hasAttribute("data-open")).toBe(false);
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
