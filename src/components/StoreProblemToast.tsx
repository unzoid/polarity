import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { onSaveFailure } from "../lib/errors";
import { useT } from "../lib/i18n";
import { keys } from "../lib/net";
import { NoticeToast, SAVE_FAILURE_MS, TOAST_OUT_MS } from "./shared/notice";

export { SAVE_FAILURE_MS, TOAST_OUT_MS };

type Shown = { kind: "failure"; message: string } | { kind: "problem"; message: string };

export function StoreProblemToast({ tv }: { tv: boolean }) {
  const t = useT();
  const { data: problem } = useQuery({ queryKey: keys.storeProblem, queryFn: api.storeProblem, staleTime: Infinity });
  const [dismissed, setDismissed] = useState(false);
  const [failure, setFailure] = useState<{ message: string } | null>(null);
  useEffect(() => onSaveFailure((message) => setFailure({ message })), []);
  const now: Shown | null = failure ? { kind: "failure", message: failure.message } : problem && !dismissed ? { kind: "problem", message: problem } : null;

  return (
    <NoticeToast
      value={now}
      onDismiss={() => (failure ? setFailure(null) : setDismissed(true))}
      tv={tv}
      timeoutMs={failure ? SAVE_FAILURE_MS : undefined}
      resetKey={failure}
      pauseOnHover
      lines
      className="store-toast"
      dataKind={(s) => (s.kind === "failure" ? "save-failed" : undefined)}
    >
      {(shown) =>
        shown.kind === "failure" ? (
          <>
            <strong>{t("errors.saveChangeFailedTitle")}</strong>
            <span>{problem ? t("errors.saveChangeUnreadableBody") : t("errors.saveChangeSessionOnlyBody")}</span>
            <span className="toast-detail">{shown.message}</span>
          </>
        ) : (
          <>
            <strong>{t("errors.storeUnreadableTitle")}</strong>
            <span>{t("errors.storeUnreadableBody")}</span>
            <span className="toast-detail">{shown.message}</span>
          </>
        )
      }
    </NoticeToast>
  );
}
