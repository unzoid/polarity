// Pre-rendered soft-glass SVG overlays (zero feGaussianBlur filters, zero RDF bloat) so default/guest avatars
// paint instantly without loading @dicebear/core or rasterizing SVG Gaussian blur pipelines per avatar.
const glassSvg = (x1: number, y1: number, r1: number, x2: number, y2: number, r2: number) =>
  `data:image/svg+xml;utf8,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" fill="none"><defs>` +
      `<radialGradient id="a" cx="${x1}%" cy="${y1}%" r="${r1}%"><stop offset="0%" stop-color="#fff" stop-opacity=".55"/><stop offset="65%" stop-color="#fff" stop-opacity=".18"/><stop offset="100%" stop-color="#fff" stop-opacity="0"/></radialGradient>` +
      `<radialGradient id="b" cx="${x2}%" cy="${y2}%" r="${r2}%"><stop offset="0%" stop-color="#fff" stop-opacity=".42"/><stop offset="60%" stop-color="#fff" stop-opacity=".12"/><stop offset="100%" stop-color="#fff" stop-opacity="0"/></radialGradient>` +
      `</defs><rect width="100" height="100" fill="url(#a)"/><rect width="100" height="100" fill="url(#b)"/></svg>`,
  )}`;

export const GLASS_AVATARS: Record<string, string> = {
  aurora: glassSvg(28, 72, 62, 82, 24, 54),
  ember: glassSvg(24, 30, 60, 74, 18, 56),
  lagoon: glassSvg(22, 24, 58, 66, 74, 56),
  dusk: glassSvg(30, 44, 62, 78, 22, 54),
  moss: glassSvg(64, 24, 58, 36, 70, 60),
  tide: glassSvg(48, 82, 60, 78, 42, 54),
  coral: glassSvg(72, 26, 58, 20, 68, 58),
  graphite: glassSvg(68, 52, 60, 26, 26, 54),
};
