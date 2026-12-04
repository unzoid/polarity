/**
 * Retired post-boot GPU blur shader warmup.
 *
 * Previously this appended 93 hidden blurred DOM nodes and decoded 48 PNG copies in a single frame
 * after startup to precompile shaders for blur-in entrances, causing a ~100ms GPU spike after boot.
 * Large-container blur entrances have been removed in favor of composite-only opacity/transform
 * transitions, so mounting warmup nodes is unnecessary. Retained as a no-op export for callers.
 */
export function warmUpBlurShaders(): void {}
