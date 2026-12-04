import "../styles/title/episode-ratings.css";
import { AnimeTitleSurface, type AnimeTitleSurfaceProps } from "../components/shared/title/AnimeTitleSurface";

/** Anime title inside the desk Netflix dialog. */
export function AnimeTitleView(props: Omit<AnimeTitleSurfaceProps, "mode" | "onClose" | "onBack">) {
  return <AnimeTitleSurface mode="desk" {...props} />;
}
