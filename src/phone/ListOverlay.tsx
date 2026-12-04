import { OptionListLayer, type OptionListProps } from "../components/shared/browseList";

export function ListOverlay<T extends string | number>(props: OptionListProps<T>) {
  return <OptionListLayer variant="overlay" {...props} />;
}
