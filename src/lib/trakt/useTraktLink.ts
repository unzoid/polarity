import { useEffect, useMemo, useState } from "react";
import { useListSpace } from "../lists/useListLink";
import { getTraktLink, type TraktLink } from "./link";
import { onTraktLinkChange, traktLinkState, type TraktLinkState } from "./linking";

/**
 * The active profile's Trakt link, read again when it links, unlinks or switches.
 * `state` is `undefined` while the keychain is being read.
 */
export function useTraktLink(): { space: string | null; link: TraktLink | undefined; state: TraktLinkState | undefined } {
  const space = useListSpace();
  const [read, setRead] = useState<{ space: string | null; link: TraktLink | undefined }>();
  const [version, setVersion] = useState(0);
  useEffect(() => onTraktLinkChange(() => setVersion((v) => v + 1)), []);
  useEffect(() => {
    let live = true;
    getTraktLink(space).then(
      (link) => live && setRead({ space, link }),
      () => live && setRead({ space, link: undefined }),
    );
    return () => {
      live = false;
    };
  }, [space, version]);
  const ready = read?.space === space;
  const link = ready ? read.link : undefined;
  const state = ready ? traktLinkState(link) : undefined;
  return useMemo(() => ({ space, link, state }), [space, link, state]);
}
