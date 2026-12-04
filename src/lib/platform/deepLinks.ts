import { call, inShell, on, type Unlisten } from "./bridge";
import { os, type Os } from "./device";

type LinkBridge = {
  polarActions?: { postMessage?: (message: string) => void };
  polarDevice?: { linksReady?: () => void; setStremioLinks?: (on: boolean) => void };
};

function android(): { linksReady: () => void; setStremioLinks: (on: boolean) => void } | null {
  if (typeof window === "undefined") return null;
  const { polarActions: actions, polarDevice: device } = window as LinkBridge;
  if (typeof actions?.postMessage === "function") {
    const post = (m: string) => actions.postMessage?.(m);
    return { linksReady: () => post("links-ready"), setStremioLinks: (on) => post(on ? "stremio-links:on" : "stremio-links:off") };
  }
  return device?.linksReady && device.setStremioLinks
    ? { linksReady: () => device.linksReady?.(), setStremioLinks: (on) => device.setStremioLinks?.(on) }
    : null;
}

export async function onDeepLinks(handler: (link: string) => void, isCancelled?: () => boolean): Promise<Unlisten> {
  const activity = android();
  if (activity) {
    const take = (e: Event) => {
      if (isCancelled?.()) return;
      const links: unknown = (e as CustomEvent).detail;
      if (Array.isArray(links)) links.forEach((l) => typeof l === "string" && handler(l));
    };
    window.addEventListener("polar-deep-link", take);
    activity.linksReady();
    return () => window.removeEventListener("polar-deep-link", take);
  }
  if (!inShell) return () => {};
  const take = () => {
    if (isCancelled?.()) return;
    void call<string[]>("deep_links_take").then((links) => {
      if (isCancelled?.()) return;
      links.forEach(handler);
    }, () => {});
  };
  const unlisten = await on("deep-link", take);
  if (isCancelled?.()) {
    unlisten();
    return () => {};
  }
  take();
  return unlisten;
}

export function stremioLinksOs(): Os | null {
  if (os === "android") return android() ? "android" : null;
  return inShell && os !== "ios" ? os : null;
}

export async function setStremioLinks(on: boolean): Promise<void> {
  const activity = android();
  if (activity) return activity.setStremioLinks(on);
  if (stremioLinksOs()) await call<void>("stremio_links_set", { on });
}
