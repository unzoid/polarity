import { expect, test } from "bun:test";
import { createElement, Fragment } from "react";
import { pillEdgeAttrs } from "../src/components/ui/pillEdge";

function MockIcon({ size = 16 }: { size?: number }) {
  return createElement("svg", { width: size, height: size });
}

test("text-only pill sets neither icon edge", () => {
  expect(pillEdgeAttrs("Save")).toEqual({});
  expect(pillEdgeAttrs(createElement("span", null, "Save"))).toEqual({});
});

test("leading icon + bare text sets data-edge-start only", () => {
  expect(pillEdgeAttrs([createElement(MockIcon, { key: "i" }), " Watch Now"])).toEqual({
    "data-edge-start": "icon",
  });
});

test("bare text + trailing icon sets data-edge-end only", () => {
  expect(pillEdgeAttrs(["4K ", createElement(MockIcon, { key: "i" })])).toEqual({
    "data-edge-end": "icon",
  });
});

test("leading icon + label + trailing icon sets both edges", () => {
  expect(
    pillEdgeAttrs([createElement(MockIcon, { key: "a" }), " IMDb ", createElement(MockIcon, { key: "b" })]),
  ).toEqual({
    "data-edge-start": "icon",
    "data-edge-end": "icon",
  });
});

test("ignores non-edge overlays like countdown sweeps and ToggleChip check slot", () => {
  expect(
    pillEdgeAttrs([
      createElement("span", { key: "c", className: "next-up-countdown" }),
      createElement(MockIcon, { key: "i" }),
      " Play Next",
    ]),
  ).toEqual({
    "data-edge-start": "icon",
  });
  expect(
    pillEdgeAttrs([createElement("span", { key: "chk", className: "toggle-chip-check" }), "4K"]),
  ).toEqual({});
});

test("unwraps fragments and handles label spans", () => {
  expect(
    pillEdgeAttrs(
      createElement(
        Fragment,
        null,
        createElement(MockIcon, { key: "i" }),
        createElement("span", { key: "l", className: "trailer-yt-label" }, "Open in YouTube"),
      ),
    ),
  ).toEqual({
    "data-edge-start": "icon",
  });
});

test("single icon child does not mark asymmetric edges", () => {
  expect(pillEdgeAttrs(createElement(MockIcon))).toEqual({});
});
