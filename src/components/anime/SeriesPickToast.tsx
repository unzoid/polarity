import { useEffect, useState } from "react";
import { onSeriesChange, type SeriesChange } from "../../lib/anime";
import { useT } from "../../lib/i18n";
import { NoticeToast } from "../shared/notice";

export const SERIES_PICK_MS = 10_000;

export function SeriesPickToast() {
  const t = useT();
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
        label: t("anime.pick.undo"),
        variant: "glass",
        className: "toast-action",
        onClick: () => {
          s.undo();
          setChange(null);
        },
      })}
    >
      {(shown) => <strong>{shown.name ? t("anime.pick.toastChanged", { name: shown.name }) : t("anime.pick.toastReset")}</strong>}
    </NoticeToast>
  );
}
