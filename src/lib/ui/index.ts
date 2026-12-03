// Hooks and helpers for the DOM: the art gate (logos wait for their art), sheet detents, the Escape/Back stack (dismiss, layer, the system Back), lazy screens, form factor, the wait for a title's logo before its name, the miss margin around panels, the on-screen keyboard, motion, viewport, fold snapping, score tones, title logo contrast, the hero glow's colour, where a picture's subject is.
// Its public surface: code outside src/lib imports this folder, code inside src/lib imports the file.

export * from "./artFocus";
export * from "./artGate";
export * from "./artSize";
export * from "./cardGhost";
export * from "./cardIntent";
export * from "./cardMotion";
export * from "./clamped";
export * from "./detents";
export * from "./dismiss";
export * from "./formFactor";
export * from "./glass";
export * from "./handFocus";
export * from "./heroGlow";
export * from "./inputModality";
export * from "./keyboard";
export * from "./layer";
export * from "./lazy";
export * from "./logoContrast";
export * from "./missMargin";
export * from "./nameWait";
export * from "./readyTogether";
export * from "./motion";
export * from "./pageDrag";
export * from "./pageFocus";
export * from "./pageMotion";
export * from "./presence";
export * from "./reducedMotion";
export * from "./score";
export * from "./shaderWarmup";
export * from "./shelfScroll";
export * from "./systemBack";
export * from "./together";
export * from "./useFoldSnap";
export * from "./useVisibleTimeout";
export * from "./viewport";
