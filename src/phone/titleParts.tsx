import type { ReactNode } from "react";
import { SurfaceAction, SurfaceListAction, SurfaceSynopsis } from "../components/shared/title/TitleSurfaceParts";
import type { MetaPreview } from "../lib/types";

export { MediaButtons, SeasonDownloadGlyph } from "../components/shared/title/TitleSurfaceParts";

export const Synopsis = ({ text }: { text?: string }) => <SurfaceSynopsis mode="phone" text={text} />;
export const Action = (props: { label: ReactNode; onClick: () => void; pressed?: boolean; disabled?: boolean; children: ReactNode }) => <SurfaceAction mode="phone" {...props} />;
export const ListAction = ({ item }: { item: MetaPreview }) => <SurfaceListAction mode="phone" item={item} />;
