import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { observeIntersection } from "./viewport";

const NEAR = 200, PAGE_CAP = 650, PLACING_CAP = 240, CAP = 1400, CAP_EMPTY = 4000;

export function pendingImages(root: Element): HTMLImageElement[] {
  const out: HTMLImageElement[] = [];
  for (const img of root.querySelectorAll("img")) {
    if (img.complete) continue;
    const r = img.getBoundingClientRect();
    if ((r.width === 0 && r.height === 0) || r.bottom < -NEAR || r.top > window.innerHeight + NEAR || r.right < 0 || r.left > window.innerWidth) continue;
    out.push(img);
  }
  return out;
}

export function imagesSettled(root: Element, cap: number): Promise<void> {
  return new Promise((resolve) => {
    const waiting = new Set(pendingImages(root));
    if (!waiting.size) return resolve();
    let settled = false;
    const done = () => {
      if (settled) return;
      settled = true;
      root.removeEventListener("load", check, true);
      root.removeEventListener("error", check, true);
      window.clearTimeout(timer);
      resolve();
    };
    const check = (e: Event) => {
      if (e.target instanceof HTMLImageElement) waiting.delete(e.target);
      for (const img of waiting) if (img.complete) waiting.delete(img);
      if (!waiting.size) queueMicrotask(done);
    };
    const timer = window.setTimeout(done, cap);
    root.addEventListener("load", check, true);
    root.addEventListener("error", check, true);
  });
}

export function placingSettled(root: Element, cap: number): Promise<void> {
  return new Promise((resolve) => {
    if (!root.querySelector("[data-placing]")) return resolve();
    const done = () => { watch.disconnect(); window.clearTimeout(timer); resolve(); };
    const watch = new MutationObserver(() => !root.querySelector("[data-placing]") && done());
    watch.observe(root, { subtree: true, childList: true, attributes: true, attributeFilter: ["data-placing"] });
    const timer = window.setTimeout(done, cap);
  });
}

export function usePageTogether<T extends HTMLElement = HTMLDivElement>(dataIn: boolean) {
  const [state, setState] = useState<"pending" | "ready" | "at-once">("pending");
  const el = useRef<T | null>(null);
  const ref = useCallback((node: T | null) => { el.current = node; }, []);
  const ready = state !== "pending";

  useLayoutEffect(() => {
    const node = el.current;
    if (ready || !node) return;
    if (dataIn && !pendingImages(node).length && !node.querySelector("[data-placing]")) return setState("at-once");
    let live = true;
    const finish = () => live && setState("ready");
    const cap = window.setTimeout(finish, dataIn ? PAGE_CAP : CAP_EMPTY);
    const frame = dataIn
      ? requestAnimationFrame(() => void Promise.all([imagesSettled(node, PAGE_CAP), placingSettled(node, PLACING_CAP)]).then(finish))
      : 0;
    return () => { live = false; window.clearTimeout(cap); cancelAnimationFrame(frame); };
  }, [dataIn, ready]);

  return { ref, ready, state };
}

export function useTogether<T extends HTMLElement = HTMLDivElement>() {
  const [ready, setReady] = useState(false);
  const el = useRef<T | null>(null);
  const ref = useCallback((node: T | null) => { el.current = node; }, []);

  useEffect(() => {
    const node = el.current;
    if (!node || ready) return;
    let frame = 0, cap = 0, done = false, visible = typeof IntersectionObserver === "undefined", scanned = false, hasAnyImg = false;
    let waiting: "nothing" | "list" | "pictures" = "nothing";
    const pendingImgs = new Set<HTMLImageElement>();
    const newlyAdded = new Set<Element>();

    const finish = () => {
      if (done) return;
      done = true;
      setReady(true);
    };
    const wait = (what: "list" | "pictures") => {
      if (waiting === what || waiting === "pictures") return;
      waiting = what;
      window.clearTimeout(cap);
      cap = window.setTimeout(finish, what === "list" ? CAP_EMPTY : CAP);
    };

    const considerImg = (img: HTMLImageElement) => {
      hasAnyImg = true;
      if (img.complete) return;
      const r = img.getBoundingClientRect();
      if (r.width === 0 && r.height === 0) return;
      if (r.bottom < -NEAR || r.top > window.innerHeight + NEAR || r.right < 0 || r.left > window.innerWidth) return;
      pendingImgs.add(img);
    };

    const scanAll = () => {
      scanned = true;
      pendingImgs.clear();
      newlyAdded.clear();
      for (const img of node.querySelectorAll("img")) considerImg(img);
    };

    const evaluate = () => {
      frame = 0;
      if (!visible || done) return;
      if (!scanned) {
        scanAll();
      } else if (newlyAdded.size) {
        for (const added of newlyAdded) {
          if (!added.isConnected) continue;
          if (added instanceof HTMLImageElement) considerImg(added);
          else for (const img of added.querySelectorAll("img")) considerImg(img);
        }
        newlyAdded.clear();
      }
      // Prune any images that completed or detached without triggering layout reads.
      for (const img of pendingImgs) {
        if (img.complete || !img.isConnected) pendingImgs.delete(img);
      }
      wait(hasAnyImg ? "pictures" : "list");
      if (hasAnyImg && pendingImgs.size === 0) finish();
    };
    const soon = () => { if (!frame && !done) frame = requestAnimationFrame(evaluate); };

    const onImgSettle = (e: Event) => {
      if (done) return;
      const target = e.target;
      if (target instanceof HTMLImageElement) {
        hasAnyImg = true;
        pendingImgs.delete(target);
        if (visible && scanned && pendingImgs.size === 0) soon();
        return;
      }
      if (visible) soon();
    };

    node.addEventListener("load", onImgSettle, true);
    node.addEventListener("error", onImgSettle, true);

    const mo = new MutationObserver((records) => {
      if (!visible || done) return;
      let relevant = false;
      for (const rec of records) {
        for (const n of rec.addedNodes) {
          if (n.nodeType === 1) { if (scanned) newlyAdded.add(n as Element); relevant = true; }
        }
        if (rec.removedNodes.length && pendingImgs.size) relevant = true;
      }
      if (relevant) soon();
    });
    mo.observe(node, { childList: true, subtree: true });

    const unobserveIo = observeIntersection(node, null, `${NEAR}px`, (entry) => {
      if (!entry.isIntersecting || visible) return;
      visible = true;
      soon();
    });

    if (visible) soon();
    return () => {
      done = true;
      cancelAnimationFrame(frame);
      window.clearTimeout(cap);
      node.removeEventListener("load", onImgSettle, true);
      node.removeEventListener("error", onImgSettle, true);
      mo.disconnect();
      unobserveIo();
      pendingImgs.clear();
      newlyAdded.clear();
    };
  }, [ready]);

  return { ref, "data-together": ready ? ("ready" as const) : ("pending" as const) };
}
