import { memo, useState } from "react";
import { OptionListLayer, type OptionListProps } from "../components/shared/browseList";

function ListDialogImpl<T extends string | number>(props: OptionListProps<T>) {
  const [everOpen, setEverOpen] = useState(props.open);
  if (props.open && !everOpen) setEverOpen(true);
  if (!everOpen) return null;
  return <OptionListLayer variant="dialog" {...props} />;
}

export const ListDialog = memo(ListDialogImpl) as typeof ListDialogImpl;
