import { useEffect, useState } from "react";

const zoomFor = (w: number, h: number) => Math.round(Math.min(2, Math.max(1, Math.min(w / 1600, h / 900))) * 100) / 100;

export function useDockZoom(on: boolean) {
  const [zoom, setZoom] = useState(() => (on ? zoomFor(window.innerWidth, window.innerHeight) : 1));
  useEffect(() => {
    if (!on) return setZoom(1);
    const update = () => setZoom(zoomFor(window.innerWidth, window.innerHeight));
    update();
    window.addEventListener("resize", update);
    return () => window.removeEventListener("resize", update);
  }, [on]);
  return zoom;
}
