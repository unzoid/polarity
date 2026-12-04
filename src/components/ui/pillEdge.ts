import { Children, Fragment, isValidElement, type ReactNode } from "react";

type ElementLike = { type: unknown; props: { children?: ReactNode; className?: string } };

function isIconChild(node: ReactNode): boolean {
  if (!isValidElement(node)) return false;
  const el = node as unknown as ElementLike;
  if (el.type === "svg") return true;
  if (typeof el.type === "string") {
    if (el.props.className?.includes("label")) return false;
    const inner = flattenChildren(el.props.children);
    return inner.length > 0 && inner.every(isIconChild);
  }
  const inner = flattenChildren(el.props.children);
  return inner.length === 0 || inner.every(isIconChild);
}

function flattenChildren(children: ReactNode): ReactNode[] {
  const out: ReactNode[] = [];
  Children.forEach(children, (child) => {
    if (child == null || typeof child === "boolean" || (typeof child === "string" && !child.trim())) return;
    if (isValidElement(child) && child.type === Fragment) {
      out.push(...flattenChildren((child.props as { children?: ReactNode }).children));
      return;
    }
    const cls = isValidElement(child) ? (child as unknown as ElementLike).props.className : undefined;
    if (cls && (cls.includes("countdown") || cls.includes("toggle-chip-check"))) return;
    out.push(child);
  });
  return out;
}

export type PillEdgeAttrs = { "data-edge-start"?: "icon"; "data-edge-end"?: "icon" };

export function pillEdgeAttrs(children: ReactNode): PillEdgeAttrs {
  const items = flattenChildren(children);
  if (items.length < 2) return {};
  const attrs: PillEdgeAttrs = {};
  if (isIconChild(items[0])) attrs["data-edge-start"] = "icon";
  if (isIconChild(items[items.length - 1])) attrs["data-edge-end"] = "icon";
  return attrs;
}
