export function warmCardGhost(src: string | undefined, sourceImg?: HTMLImageElement | null) {
  if (!src || (sourceImg?.complete && sourceImg.naturalWidth > 0)) return;
  const img = new Image();
  img.decoding = "async";
  img.src = src;
}

export function cardGhostParts(src: string, _sourceImg?: HTMLImageElement | null) {
  const make = <K extends keyof HTMLElementTagNameMap>(tag: K, className: string) =>
    Object.assign(document.createElement(tag), { className });
  const panel = make("div", "card-ghost-panel");
  const media = make("div", "card-ghost-media");
  const img = (cls: string) => Object.assign(make("img", cls), { alt: "", decoding: "sync", src });
  const soft = img("card-ghost-soft");
  const sharp = img("card-ghost-sharp");
  media.append(soft, sharp);
  return { panel, media, soft, sharp };
}
