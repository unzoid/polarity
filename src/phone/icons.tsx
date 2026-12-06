import Bell from "@heroicons/react/24/outline/BellIcon";
import Check from "@heroicons/react/24/outline/CheckIcon";
import ChevronDown from "@heroicons/react/24/outline/ChevronDownIcon";
import Cog from "@heroicons/react/24/outline/Cog6ToothIcon";
import Film from "@heroicons/react/24/outline/FilmIcon";
import MagnifyingGlass from "@heroicons/react/24/outline/MagnifyingGlassIcon";
import Pencil from "@heroicons/react/24/outline/PencilIcon";
import Plus from "@heroicons/react/24/outline/PlusIcon";
import Question from "@heroicons/react/24/outline/QuestionMarkCircleIcon";
import SpeakerWave from "@heroicons/react/24/outline/SpeakerWaveIcon";
import SpeakerXMark from "@heroicons/react/24/outline/SpeakerXMarkIcon";
import User from "@heroicons/react/24/outline/UserIcon";
import XMark from "@heroicons/react/24/outline/XMarkIcon";
import type { ComponentType, CSSProperties, ReactNode, SVGProps } from "react";

type Props = { size?: number; stroke?: number; className?: string };
type Hero = ComponentType<SVGProps<SVGSVGElement>>;

const sized = (size: number) => ({ "data-pt-icon": "", style: { "--icon-size": size } as CSSProperties });

const line =
  (Icon: Hero, defaultStroke = 1.6) =>
  ({ size = 24, stroke = defaultStroke, className }: Props) => (
    <Icon width={size} height={size} {...sized(size)} strokeWidth={stroke} className={className} aria-hidden focusable={false} />
  );

const stroked =
  (paths: string[], defaultStroke = 1.7) =>
  ({ size = 24, stroke = defaultStroke, className }: Props) => (
    <svg width={size} height={size} {...sized(size)} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeLinecap="round" strokeLinejoin="round" className={className} aria-hidden focusable={false}>
      {paths.map((d) => (
        <path key={d} strokeWidth={stroke} d={d} />
      ))}
    </svg>
  );

const filled =
  (body: ReactNode, defaultSize = 24, viewBox = "0 0 24 24") =>
  ({ size = defaultSize, className }: { size?: number; className?: string }) => (
    <svg width={size} height={size} {...sized(size)} viewBox={viewBox} className={className} aria-hidden focusable={false}>
      {body}
    </svg>
  );

export const IconSearch = line(MagnifyingGlass, 1.8);
export const IconBell = line(Bell);
export const IconPlus = line(Plus, 1.5);
export const IconCheck = line(Check);
export const IconClose = line(XMark, 1.8);
export const IconChevronDown = line(ChevronDown, 2.2);
export const IconTrailer = line(Film, 1.5);
export const IconPencil = line(Pencil);
export const IconSettings = line(Cog);
export const IconAccount = line(User);
export const IconHelp = line(Question);
export const IconSound = line(SpeakerWave, 1.8);
export const IconMuted = line(SpeakerXMark, 1.8);

export const IconBack = stroked(["M14.9 19.5 7.4 12l7.5-7.5"], 2);
export const IconChevronRight = stroked(["m9.1 4.5 7.5 7.5-7.5 7.5"], 2);
export const IconHome = stroked(["M4.5 10.2 12 4.6l7.5 5.6V19a1.5 1.5 0 0 1-1.5 1.5H6A1.5 1.5 0 0 1 4.5 19z", "M9.5 15.2h5"]);
export const IconDownload = stroked(["M12 3.5v12.2M7 10.9l5 5 5-5", "M3.8 20h16.4"]);
export const IconSources = stroked(["M3.25 6h10.75M3.25 11.5h10.75M3.25 17h6.75", "M16 12.75v6.5l4.75-3.25z"], 1.5);
export const IconSignOut = stroked(["M13.5 4.5H6A1.5 1.5 0 0 0 4.5 6v12A1.5 1.5 0 0 0 6 19.5h7.5", "M10 12h10m-3.5-3.5L20 12l-3.5 3.5"], 1.6);
export const IconAnime = stroked([
  "M12 21c-3.6 0-6.3-2.6-6.3-6 0-2.5 1.4-4.4 2.9-5.9.4 1.4 1.3 2.4 2.3 2.8-.3-3.4 1.2-6.4 4.1-8.4-.2 2.8.9 4.7 2.4 6.4 1.6 1.7 2.9 3.4 2.9 5.4 0 3.2-2.8 5.7-6.3 5.7zm0 0c-1.7 0-2.9-1.2-2.9-2.8 0-1.4.9-2.4 1.9-3.3.3.8.9 1.3 1.6 1.4.1-1.1.5-2 1.2-2.7.9 1.1 1.4 2.2 1.4 3.4 0 2.4-1.5 4-3.2 4z",
]);

export const IconPlay = filled(<path fill="currentColor" d="M7.6 4.1c0-.82.9-1.32 1.58-.86l11.52 7.86c.58.39.58 1.41 0 1.8L9.18 20.76c-.68.46-1.58-.04-1.58-.86z" />);
export const IconPlayRing = filled(
  <>
    <circle cx="18" cy="18" r="16.4" fill="none" stroke="currentColor" strokeWidth="2.2" />
    <path fill="currentColor" d="M15.1 11.75c0-.64.72-1.04 1.26-.68l9.14 6.08c.52.35.52 1.35 0 1.7l-9.14 6.08c-.54.36-1.26-.04-1.26-.68z" />
  </>,
  36,
  "0 0 36 36",
);
export const BrandMark = filled(
  <path
    fill="currentColor"
    fillRule="evenodd"
    d="M5.61 2H17.97V5.19H10.69L16.29 9.99A6.67 6.81 0 1 1 9.92 8.74L5.61 5.06ZM8.94 15.19a3.06 3.47 0 1 0 6.12 0a3.06 3.47 0 1 0 -6.12 0Z"
  />,
  26,
);
