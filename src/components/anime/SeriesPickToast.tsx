import { useEffect, useState } from "react";
import { onSeriesChange, type SeriesChange } from "../../lib/anime";
import { NoticeToast } from "../shared/notice";

export const SERIES_PICK_MS = 10_000;

export function SeriesPickToast() {
  const [change, setChange] = useState<SeriesChange | null>(null);
  useEffect(() => onSeriesChange(setChange), []);
  return (
    <NoticeToast
      value={change}
      onDismiss={() => setChange(null)}
      timeoutMs={SERIES_PICK_MS}
      pauseOnHover
      dataKind="series-pick"
      action={(s) => ({
        label: "Undo",
        variant: "glass",
        className: "toast-action",
        onClick: () => {
          s.undo();
          setChange(null);
        },
      })}
    >
      {(shown) => <strong>{shown.name ? `Plays from ${shown.name} now` : "Back to Polarity's match"}</strong>}
    </NoticeToast>
  );
}
