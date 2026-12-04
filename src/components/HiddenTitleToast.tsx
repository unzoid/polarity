import { useEffect, useState } from "react";
import { onTitleHidden, unhideTitle } from "../lib/library/hiddenTitles";
import type { MetaPreview } from "../lib/types";
import { Hidden } from "./icons";
import { NoticeToast } from "./shared/notice";

export const HIDDEN_TOAST_MS = 8_000;

export function HiddenTitleToast({ tv }: { tv: boolean }) {
  const [item, setItem] = useState<(MetaPreview & { key: number }) | null>(null);
  useEffect(() => onTitleHidden((it) => setItem({ ...it, key: Date.now() })), []);
  return (
    <NoticeToast
      value={item}
      onDismiss={() => setItem(null)}
      tv={tv}
      timeoutMs={HIDDEN_TOAST_MS}
      resetKey={item?.key}
      pauseOnHover
      lines={tv}
      icon={<Hidden className="toast-icon" />}
      dataKind="title-hidden"
      itemKey={(s) => s.key}
      action={(s) => ({
        label: "Undo",
        variant: "glass",
        className: "toast-action",
        onClick: () => {
          unhideTitle(s.id);
          setItem(null);
        },
      })}
    >
      {(shown) => (
        <>
          <strong>{shown.name} is hidden</strong>
          {tv && <span>Its page can unhide it.</span>}
        </>
      )}
    </NoticeToast>
  );
}
