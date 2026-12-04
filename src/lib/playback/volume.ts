/** Volume slider position (0–1, Stevens loudness exponent 0.6) → linear amplitude and mpv cubic volume. */
const LOUDNESS_EXPONENT = 0.6;
export const MAX_VOLUMES = [1, 1.5, 2] as const;

export const sliderAmplitude = (position: number, limit = 1): number =>
  position > 0 ? Math.min(limit, position) ** (1 / LOUDNESS_EXPONENT) : 0;

export const mpvVolume = (amplitude: number): number =>
  amplitude > 0 ? Math.min(200, Math.round(Math.cbrt(amplitude) * 1000) / 10) : 0;
