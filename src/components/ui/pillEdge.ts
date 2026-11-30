import { Children, Fragment, isValidElement, type ReactNode } from "react";

type ElementLike = {
  type: unknown;
  props: {
    children?: ReactNode;
    className?: string;
    "aria-hidden"?: boolean | "true" | "false";
    size?: number;
  };
};

/**
 * Background overlays or collapsible slots rendered inside a pill button that don't
 * occupy an optical edge at rest (countdown sweeps, ToggleChip's animated check).
 */
function isNonEdgeOverlay(el: ElementLike): boolean {
  const cls = el.props.className;
  if (!cls) return false;
  return cls.includes("countdown") || cls.includes("toggle-chip-check");
}

/**
 * True when a React child is a glyph/icon sitting directly at a pill's start or end
 * (an `<svg>`, an icon component, `<SwapIcon>`, `<BrandIcon>`, `<Spinner>`, etc.),
 * rather than a text label or label wrapper.
 */
function isIconChild(node: ReactNode): boolean {
  if (!isValidElement(node)) return false;
  const el = node as unknown as ElementLike;
  if (el.type === "svg") return true;
  if (typeof el.type === "string") {
    // A `<span>` wrapping text (e.g. `.trailer-yt-label`, `.party-copy-label`) is a label;
    // a `<span>` carrying only an icon or marked aria-hidden with no text is an icon wrapper.
    if (el.props.className?.includes("label")) return false;
    const inner = flattenChildren(el.props.children);
    return inner.length > 0 && inner.every(isIconChild);
  }
  // Function/memo component (Heroicons, custom icons, SwapIcon, BrandIcon, Spinner):
  // icons take no text children (or only icon children).
  const inner = flattenChildren(el.props.children);
  return inner.length === 0 || inner.every(isIconChild);
}

function flattenChildren(children: ReactNode): ReactNode[] {
  const out: ReactNode[] = [];
  Children.forEach(children, (child) => {
    if (child == null || typeof child === "boolean") return;
    if (typeof child === "string" && child.trim() === "") return;
    if (isValidElement(child) && child.type === Fragment) {
      out.push(...flattenChildren((child.props as { children?: ReactNode }).children));
      return;
    }
    if (isValidElement(child) && isNonEdgeOverlay(child as unknown as ElementLike)) return;
    out.push(child);
  });
  return out;
}

export type PillEdgeAttrs = {
  "data-edge-start"?: "icon";
  "data-edge-end"?: "icon";
};

/**
 * Classifies whether a pill's leading and/or trailing edge holds an icon so CSS can
 * center icons concentrically inside the pill's semicircular caps while giving text
 * ends π-compensated optical padding (styles/ui/button.css, styles/ui/chip.css).
 */
export function pillEdgeAttrs(children: ReactNode): PillEdgeAttrs {
  const items = flattenChildren(children);
  if (items.length < 2) return {};
  const attrs: PillEdgeAttrs = {};
  if (isIconChild(items[0])) attrs["data-edge-start"] = "icon";
  if (isIconChild(items[items.length - 1])) attrs["data-edge-end"] = "icon";
  return attrs;
}
