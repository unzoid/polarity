/**
 * Whether Liquid Glass (`@glass-sdk/liquid-glass`) should be drawn here: WebGL2 a worker can draw with, on a real GPU.
 *
 * Where WebGL falls back to software (SwiftShader, llvmpipe, Windows' Basic Render driver: a VM, Remote Desktop, a
 * blocklisted driver), every frame of glass takes the renderer about 100 ms and the page's own frames stall behind
 * it for seconds, so the glass is left out and the surfaces keep their CSS look. `failIfMajorPerformanceCaveat` isn't
 * enough on its own: Chromium grants it to SwiftShader. Asked once, then remembered.
 */
let usable: boolean | undefined;

const SOFTWARE = /swiftshader|llvmpipe|softpipe|software|basic render|mesa offscreen|swrast/i;

export function glassUsable(): boolean {
  if (usable !== undefined) return usable;
  usable = false;
  if (typeof WebGL2RenderingContext === "undefined" || typeof OffscreenCanvas === "undefined" || typeof Worker === "undefined") return usable;
  try {
    const gl = document.createElement("canvas").getContext("webgl2", { failIfMajorPerformanceCaveat: true });
    if (!gl) return usable;
    const info = gl.getExtension("WEBGL_debug_renderer_info");
    const renderer = String(gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER) ?? "");
    usable = !SOFTWARE.test(renderer);
    gl.getExtension("WEBGL_lose_context")?.loseContext();
  } catch {
    usable = false;
  }
  return usable;
}
