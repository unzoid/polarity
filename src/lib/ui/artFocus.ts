export function artFocusX(px: ArrayLike<number>, width: number): number {
  const n = Math.floor(px.length / 4);
  if (width < 3 || n < width * 2) return 0.5;
  const height = Math.floor(n / width);
  const lum = (x: number, y: number) => {
    const i = (y * width + x) * 4;
    return 0.299 * px[i] + 0.587 * px[i + 1] + 0.114 * px[i + 2];
  };
  const energy = new Float64Array(width);
  for (let y = 0; y < height - 1; y++)
    for (let x = 0; x < width - 1; x++) {
      const l = lum(x, y);
      energy[x] += Math.abs(l - lum(x + 1, y)) + Math.abs(l - lum(x, y + 1));
    }
  energy[width - 1] = energy[width - 2];
  const mean = energy.reduce((a, b) => a + b, 0) / width;
  let total = 0, at = 0;
  for (let x = 0; x < width; x++) {
    const k = Math.max(0, energy[x] - mean);
    total += k;
    at += k * (x + 0.5);
  }
  return total > 0 ? at / total / width : 0.5;
}

export const focusPosition = (focus: number, shown: number): number =>
  shown >= 1 ? 0.5 : Math.min(1, Math.max(0, (focus - shown / 2) / (1 - shown)));
