/**
 * Retired post-boot GPU blur shader warmup.
 * Large-container blur entrances have been removed in favor of composite-only opacity/transform
 * transitions, so mounting warmup nodes is unnecessary. Retained as a no-op export for callers.
 */
export function warmUpBlurShaders(): void {}
