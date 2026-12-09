import { useEffect, useState } from "react";
import { useT } from "../lib/i18n";
import { onTitleHidden, unhideTitle } from "../lib/library/hiddenTitles";
import type { MetaPreview } from "../lib/types";
import { Hidden } from "./icons";
import { NoticeToast } from "./shared/notice";

export const HIDDEN_TOAST_MS = 8_000;

export function HiddenTitleToast({ tv }: { tv: boolean }) {
  const t = useT();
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
        label: t("browse.continue.undo"),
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
          <strong>{t("browse.hidden.titleIsHidden", { title: shown.name })}</strong>
          {tv && <span>{t("browse.hidden.tvHint")}</span>}
        </>
      )}
    </NoticeToast>
  );
}
