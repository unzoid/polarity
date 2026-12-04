import { OptionListLayer, type OptionListProps } from "../components/shared/browseList";

export function ListDialog<T extends string | number>(props: OptionListProps<T>) {
  return <OptionListLayer variant="dialog" {...props} />;
}
