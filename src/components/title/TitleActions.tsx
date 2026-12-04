import { Fragment, useId, useState, type CSSProperties, type ReactNode } from "react";
import { useOptionalAccount } from "../../lib/account";
import { useDownload } from "../../lib/library";
import { partyAvailable, useParty } from "../../lib/party";
import type { PlayRequest } from "../../lib/playback";
import type { MetaPreview } from "../../lib/types";
import { useFormFactor } from "../../lib/ui";
import { DownloadButton } from "../DownloadButton";
import { Close, More, Play, Reset, Sources, Trailer, WatchParty } from "../icons";
import { PlaylistButton } from "../Playlists";
import { Button, IconButton } from "../ui/Button";
import { Tip } from "../ui/Tooltip";
import { LibraryButton } from "./LibraryButton";
import type { SourcePickerState } from "./SourcePicker";
import { TraktRating } from "./TraktRating";

export type TitleActionsProps = {
  request: PlayRequest | null | undefined | false | ""; picker: SourcePickerState; label: string; resume: boolean;
  playTitle?: string; loading?: boolean; onWarm?: () => void; onTrailer?: () => void;
  item?: MetaPreview; playlist?: boolean; download?: boolean; more?: ReactNode; children?: ReactNode;
};

/** Classic title page action row: Play, Trailer, Library, and More (or inline on phone). */
export function TitleActions({ request, picker, label, resume, playTitle, loading, onWarm, onTrailer, item, playlist, download, more, children }: TitleActionsProps) {
  const phone = useFormFactor().form === "phone", profile = useOptionalAccount()?.profile ?? null, party = useParty();
  const { download: d, pending } = useDownload(item && download ? item.id : undefined);
  const downloadBusy = !!pending || (!!d && d.state !== "done"), downloadButton = item && download && <DownloadButton item={item} />;
  const lesser = [
    !!request && partyAvailable() && !!profile && !party && (
      <Tip key="watch-party" content="Watch Together" side="top">
        <IconButton variant="glass" onClick={() => picker.play({ ...request, startParty: true })} label="Watch Together"><WatchParty size={19} /></IconButton>
      </Tip>
    ),
    item && playlist && <PlaylistButton key="playlist" item={item} />,
    <Tip key="sources" content="Choose source" side="top" disabled={!request}>
      <IconButton variant="glass" disabled={!request} onClick={() => request && picker.choose(request)} label="Choose source"><Sources size={19} /></IconButton>
    </Tip>,
    !downloadBusy && downloadButton && <Fragment key="download">{downloadButton}</Fragment>,
    item && <TraktRating key="trakt" item={item} />,
    more && <Fragment key="more">{more}</Fragment>,
  ];

  return (
    <div className="detail-actions">
      <Button variant="primary" className="detail-play" disabled={!request} busy={!request && loading} onClick={() => request && picker.play(request)} onPointerEnter={onWarm} title={!request && loading ? "Loading…" : playTitle}>
        {resume ? <Reset size={18} strokeWidth={2.5} /> : <Play size={18} fill="currentColor" />}{label}
      </Button>
      <div className="detail-actions-row">
        {onTrailer && (phone
          ? <Tip content="Trailer" side="top"><IconButton variant="glass" onClick={onTrailer} label="Trailer"><Trailer size={20} /></IconButton></Tip>
          : <Button variant="glass" className="detail-trailer-btn" onClick={onTrailer}><Trailer size={18} />Trailer</Button>)}
        {item && <LibraryButton item={item} />}
        {downloadBusy && downloadButton}
        {phone ? lesser : <MoreActions>{lesser}</MoreActions>}
        {children}
      </div>
    </div>
  );
}

function MoreActions({ children }: { children: ReactNode[] }) {
  const [open, setOpen] = useState(false), id = useId(), items = children.filter(Boolean);
  if (!items.length) return null;
  return (
    <div className="detail-more" data-open={open || undefined} onKeyDown={(e) => { if (open && e.key === "Escape") { e.stopPropagation(); setOpen(false); } }}>
      <Tip content={open ? "Fewer actions" : "More actions"} side="top">
        <IconButton variant="glass" className="detail-more-toggle" label={open ? "Fewer actions" : "More actions"} aria-expanded={open} aria-controls={id} onClick={() => setOpen((o) => !o)}>
          <More size={20} className="detail-more-dots" /><Close size={18} className="detail-more-close" />
        </IconButton>
      </Tip>
      <div className="detail-more-tray" id={id} inert={!open}>
        <div className="detail-more-items">{items.map((node, i) => <span key={i} className="detail-more-item" style={{ "--i": i } as CSSProperties}>{node}</span>)}</div>
      </div>
    </div>
  );
}
