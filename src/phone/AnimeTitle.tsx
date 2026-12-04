import { memo } from "react";
import { AnimeTitleSurface, type AnimeTitleSurfaceProps } from "../components/shared/title/AnimeTitleSurface";

/** An anime in the phone's title sheet. */
export const AnimeTitle = memo(function AnimeTitle(props: Omit<AnimeTitleSurfaceProps, "mode" | "fallbackArt"> & { top: boolean; onClose: () => void }) {
  return <AnimeTitleSurface mode="phone" {...props} />;
});
