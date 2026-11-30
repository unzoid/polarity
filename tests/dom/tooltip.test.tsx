import { afterEach, expect, test } from "bun:test";
import { Tip } from "../../src/components/ui/Tooltip";
import { render, unmountRendered } from "./render";

afterEach(unmountRendered);

test("Tip merges directly onto its trigger without adding wrapper elements and renders content + shortcut keycaps", async () => {
  const { container } = await render(
    <div className="toolbar">
      <Tip content="Mute" shortcut="Ctrl+M" side="bottom">
        <button type="button" className="btn-mute" aria-label="Mute">
          M
        </button>
      </Tip>
    </div>,
  );

  // Trigger stays a direct child of .toolbar (zero extra wrapper <div>).
  const trigger = container.querySelector<HTMLButtonElement>(".toolbar > button.btn-mute");
  expect(trigger).not.toBeNull();
  expect(trigger?.getAttribute("data-slot")).toBe("tooltip-trigger");

  // Tooltip content is mounted in the DOM (in-place when showPopover exists, portaled to body in happy-dom)
  // with label text + formatted <kbd> shortcut keycaps.
  const tip = document.querySelector<HTMLElement>("[data-slot='tooltip-content'].ui-tip");
  expect(tip).not.toBeNull();
  expect(tip?.querySelector(".ui-tip-text")?.textContent).toBe("Mute");
  const keys = [...(tip?.querySelectorAll(".ui-tip-key") ?? [])].map((el) => el.textContent);
  expect(keys).toEqual(["Ctrl", "M"]);
});

test("Tip renders its child directly with no tooltip when content is empty", async () => {
  const { container } = await render(
    <Tip content={undefined}>
      <button type="button" className="plain-btn">
        Play
      </button>
    </Tip>,
  );

  const btn = container.querySelector<HTMLButtonElement>("button.plain-btn");
  expect(btn).not.toBeNull();
  expect(btn?.getAttribute("data-slot")).toBeNull();
  expect(document.querySelector("[data-slot='tooltip-content']")).toBeNull();
});
