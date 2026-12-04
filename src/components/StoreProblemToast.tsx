import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { onSaveFailure } from "../lib/errors";
import { keys } from "../lib/net";
import { NoticeToast, SAVE_FAILURE_MS, TOAST_OUT_MS } from "./shared/notice";

export { SAVE_FAILURE_MS, TOAST_OUT_MS };

type Shown = { kind: "failure"; message: string } | { kind: "problem"; message: string };

export function StoreProblemToast({ tv }: { tv: boolean }) {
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
            <strong>Couldn't save your change</strong>
            <span>{problem ? "Polarity couldn't read its saved data, so changes last only until it quits." : "It's kept until Polarity quits."}</span>
            <span className="toast-detail">{shown.message}</span>
          </>
        ) : (
          <>
            <strong>Your saved data couldn't be read</strong>
            <span>Changes now won't be saved. Quit Polarity, check the file, then open it again.</span>
            <span className="toast-detail">{shown.message}</span>
          </>
        )
      }
    </NoticeToast>
  );
}
