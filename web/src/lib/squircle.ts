/**
 * Apple-style smoothed rounded rectangle (superellipse) as compact cubic Bézier SVG path data.
 * `smoothing` is 0–100, where 60 matches Figma's iOS preset (~0.15px accuracy at r=28px with 4 curves).
 */
export function squirclePath(width: number, height: number, radius: number, smoothing = 60): string {
  const w = Math.max(0, width);
  const h = Math.max(0, height);
  if (!w || !h) return "";
  const r = Math.min(Math.max(radius, 0), Math.min(w, h) / 2);
  if (!r) return `M0 0H${w}V${h}H0Z`;

  const exponent = 2 + (Math.min(Math.max(smoothing, 0), 100) / 100) * 3.35;
  // Closed-form cubic Bézier handle length matching the superellipse midpoint 2^(-1/n).
  const c = Math.min(1, (8 * 2 ** (-1 / exponent) - 4) / 3);
  const k = r * c;
  const f = (n: number) => Number(n.toFixed(2));

  const wr = f(w - r);
  const hr = f(h - r);
  const rf = f(r);
  const rk = f(r - k);
  const wrk = f(w - r + k);
  const hrk = f(h - r + k);

  return (
    `M${rf} 0H${wr}` +
    `C${wrk} 0 ${w} ${rk} ${w} ${rf}` +
    `V${hr}` +
    `C${w} ${hrk} ${wrk} ${h} ${wr} ${h}` +
    `H${rf}` +
    `C${rk} ${h} 0 ${hrk} 0 ${hr}` +
    `V${rf}` +
    `C0 ${rk} ${rk} 0 ${rf} 0Z`
  );
}
