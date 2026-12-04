import * as S16 from "@heroicons/react/16/solid";
import * as S20 from "@heroicons/react/20/solid";
import * as S24 from "@heroicons/react/24/solid";
import type { ComponentType, ReactNode, SVGProps } from "react";

type HeroIcon = ComponentType<SVGProps<SVGSVGElement>>;
export type IconProps = Omit<SVGProps<SVGSVGElement>, "ref"> & { size?: number | string };
export type Icon = ComponentType<IconProps>;

export const iconLength = (size: number | string) => (typeof size === "number" ? `${size / 16}rem` : size);

function icon(large: HeroIcon, mini: HeroIcon, micro: HeroIcon, opticalX?: string): Icon {
  return function AppIcon({ size = 24, fill: _fill, strokeWidth: _stroke, style, ...rest }: IconProps) {
    const px = typeof size === "number" ? size : 24;
    const Cut = px <= 16 ? micro : px <= 20 ? mini : large;
    const length = iconLength(size);
    const mergedStyle = opticalX
      ? { ...style, transform: style?.transform ? `${style.transform} translateX(${opticalX})` : `translateX(${opticalX})` }
      : style;
    return <Cut width={length} height={length} style={mergedStyle} aria-hidden {...rest} />;
  };
}

export const AlertCircle = icon(S24.ExclamationCircleIcon, S20.ExclamationCircleIcon, S16.ExclamationCircleIcon);
export const ArrowDown = icon(S24.ArrowDownIcon, S20.ArrowDownIcon, S16.ArrowDownIcon);
export const ArrowUp = icon(S24.ArrowUpIcon, S20.ArrowUpIcon, S16.ArrowUpIcon);
export const ArrowUpRight = icon(S24.ArrowUpRightIcon, S20.ArrowUpRightIcon, S16.ArrowUpRightIcon);
export const ArrowLeft = icon(S24.ArrowLeftIcon, S20.ArrowLeftIcon, S16.ArrowLeftIcon);
export const Backspace = icon(S24.BackspaceIcon, S20.BackspaceIcon, S16.BackspaceIcon);
export const Captions = icon(S24.ChatBubbleBottomCenterTextIcon, S20.ChatBubbleBottomCenterTextIcon, S16.ChatBubbleBottomCenterTextIcon);
export const Check = icon(S24.CheckIcon, S20.CheckIcon, S16.CheckIcon);
export const Watched = icon(S24.CheckCircleIcon, S20.CheckCircleIcon, S16.CheckCircleIcon);
export const CheckAll = Watched;
export const ChevronDown = icon(S24.ChevronDownIcon, S20.ChevronDownIcon, S16.ChevronDownIcon);
export const ChevronLeft = icon(S24.ChevronLeftIcon, S20.ChevronLeftIcon, S16.ChevronLeftIcon, "-3.5%");
export const ChevronRight = icon(S24.ChevronRightIcon, S20.ChevronRightIcon, S16.ChevronRightIcon, "3.5%");
export const Close = icon(S24.XMarkIcon, S20.XMarkIcon, S16.XMarkIcon);
export const Copy = icon(S24.Square2StackIcon, S20.Square2StackIcon, S16.Square2StackIcon);
export const LinkIcon = icon(S24.LinkIcon, S20.LinkIcon, S16.LinkIcon);
export const Share = icon(S24.ArrowUpOnSquareIcon, S20.ArrowUpOnSquareIcon, S16.ArrowUpOnSquareIcon);
export const LogIcon = icon(S24.DocumentTextIcon, S20.DocumentTextIcon, S16.DocumentTextIcon);
export const Controls = icon(S24.CommandLineIcon, S20.CommandLineIcon, S16.CommandLineIcon);
export const Desktop = icon(S24.ComputerDesktopIcon, S20.ComputerDesktopIcon, S16.ComputerDesktopIcon);
export const Bell = icon(S24.BellIcon, S20.BellIcon, S16.BellIcon);
export const Edit = icon(S24.PencilIcon, S20.PencilIcon, S16.PencilIcon);
export const Episodes = icon(S24.RectangleStackIcon, S20.RectangleStackIcon, S16.RectangleStackIcon);
export const ExitFullscreen = icon(S24.ArrowsPointingInIcon, S20.ArrowsPointingInIcon, S16.ArrowsPointingInIcon);
export const Fullscreen = icon(S24.ArrowsPointingOutIcon, S20.ArrowsPointingOutIcon, S16.ArrowsPointingOutIcon);
export const Grid = icon(S24.Squares2X2Icon, S20.Squares2X2Icon, S16.Squares2X2Icon);
export const Grip = icon(S24.Bars2Icon, S20.Bars2Icon, S16.Bars2Icon);
export const Hidden = icon(S24.EyeSlashIcon, S20.EyeSlashIcon, S16.EyeSlashIcon);
export const Info = icon(S24.InformationCircleIcon, S20.InformationCircleIcon, S16.InformationCircleIcon);
export const Download = icon(S24.ArrowDownTrayIcon, S20.ArrowDownTrayIcon, S16.ArrowDownTrayIcon);
export const DownloadAll = icon(S24.ArrowDownOnSquareStackIcon, S20.ArrowDownOnSquareStackIcon, S16.ArrowDownOnSquareStackIcon);
export const Instant = icon(S24.BoltIcon, S20.BoltIcon, S16.BoltIcon);
export const Key = icon(S24.KeyIcon, S20.KeyIcon, S16.KeyIcon);
export const LayoutList = icon(S24.ListBulletIcon, S20.ListBulletIcon, S16.ListBulletIcon);
export const PlaylistIcon = LayoutList;
export const LayoutRow = icon(S24.ViewColumnsIcon, S20.ViewColumnsIcon, S16.ViewColumnsIcon);
export const Lock = icon(S24.LockClosedIcon, S20.LockClosedIcon, S16.LockClosedIcon);
export const Minus = icon(S24.MinusIcon, S20.MinusIcon, S16.MinusIcon);
export const Moon = icon(S24.MoonIcon, S20.MoonIcon, S16.MoonIcon);
export const Shuffle = icon(S24.ArrowsRightLeftIcon, S20.ArrowsRightLeftIcon, S16.ArrowsRightLeftIcon);
export const Feedback = icon(S24.ChatBubbleLeftEllipsisIcon, S20.ChatBubbleLeftEllipsisIcon, S16.ChatBubbleLeftEllipsisIcon);
export const More = icon(S24.EllipsisHorizontalIcon, S20.EllipsisHorizontalIcon, S16.EllipsisHorizontalIcon);
export const Warning = icon(S24.ExclamationTriangleIcon, S20.ExclamationTriangleIcon, S16.ExclamationTriangleIcon);
export const Pause = icon(S24.PauseIcon, S20.PauseIcon, S16.PauseIcon);
export const Picture = icon(S24.PhotoIcon, S20.PhotoIcon, S16.PhotoIcon);
export const Play = icon(S24.PlayIcon, S20.PlayIcon, S16.PlayIcon, "7%");
export const Plus = icon(S24.PlusIcon, S20.PlusIcon, S16.PlusIcon);
export const Power = icon(S24.PowerIcon, S20.PowerIcon, S16.PowerIcon);
export const Profile = icon(S24.UserCircleIcon, S20.UserCircleIcon, S16.UserCircleIcon);
export const Puzzle = icon(S24.PuzzlePieceIcon, S20.PuzzlePieceIcon, S16.PuzzlePieceIcon);
export const Reset = icon(S24.ArrowUturnLeftIcon, S20.ArrowUturnLeftIcon, S16.ArrowUturnLeftIcon);
export const Search = icon(S24.MagnifyingGlassIcon, S20.MagnifyingGlassIcon, S16.MagnifyingGlassIcon);
export const Services = icon(S24.CloudIcon, S20.CloudIcon, S16.CloudIcon);
export const Settings = icon(S24.Cog6ToothIcon, S20.Cog6ToothIcon, S16.Cog6ToothIcon);
export const SignOut = icon(S24.ArrowRightStartOnRectangleIcon, S20.ArrowRightStartOnRectangleIcon, S16.ArrowRightStartOnRectangleIcon);
export const Store = icon(S24.BuildingStorefrontIcon, S20.BuildingStorefrontIcon, S16.BuildingStorefrontIcon);
export const Star = icon(S24.StarIcon, S20.StarIcon, S16.StarIcon);
export const OpenFile = icon(S24.ArrowUpTrayIcon, S20.ArrowUpTrayIcon, S16.ArrowUpTrayIcon);
export const Folder = icon(S24.FolderOpenIcon, S20.FolderOpenIcon, S16.FolderOpenIcon);
export const Calendar = icon(S24.CalendarDaysIcon, S20.CalendarDaysIcon, S16.CalendarDaysIcon);
export const SkipForward = icon(S24.ForwardIcon, S20.ForwardIcon, S16.ForwardIcon);
export const Sources = icon(S24.QueueListIcon, S20.QueueListIcon, S16.QueueListIcon);
export const Speed = icon(S24.ClockIcon, S20.ClockIcon, S16.ClockIcon);
export const Clock = Speed;
export const Trash = icon(S24.TrashIcon, S20.TrashIcon, S16.TrashIcon);
export const Trailer = icon(S24.FilmIcon, S20.FilmIcon, S16.FilmIcon);
export const Tv = icon(S24.TvIcon, S20.TvIcon, S16.TvIcon);
export const Filters = icon(S24.AdjustmentsHorizontalIcon, S20.AdjustmentsHorizontalIcon, S16.AdjustmentsHorizontalIcon);
export const Adjustments = Filters;
export const Fire = icon(S24.FireIcon, S20.FireIcon, S16.FireIcon);
export const Users = icon(S24.UsersIcon, S20.UsersIcon, S16.UsersIcon);
export const WatchParty = icon(S24.UserGroupIcon, S20.UserGroupIcon, S16.UserGroupIcon);
export const Volume = icon(S24.SpeakerWaveIcon, S20.SpeakerWaveIcon, S16.SpeakerWaveIcon);
export const PlayCircle = icon(S24.PlayCircleIcon, S20.PlayCircleIcon, S16.PlayCircleIcon);
export const DownloadCircle = icon(S24.ArrowDownCircleIcon, S20.ArrowDownCircleIcon, S16.ArrowDownCircleIcon);
export const Globe = icon(S24.GlobeAltIcon, S20.GlobeAltIcon, S16.GlobeAltIcon);
export const PaintBrush = icon(S24.PaintBrushIcon, S20.PaintBrushIcon, S16.PaintBrushIcon);
export const Home = icon(S24.HomeIcon, S20.HomeIcon, S16.HomeIcon);
export const VolumeMuted = icon(S24.SpeakerXMarkIcon, S20.SpeakerXMarkIcon, S16.SpeakerXMarkIcon);
export const Brightness = icon(S24.SunIcon, S20.SunIcon, S16.SunIcon);
export const Unlock = icon(S24.LockOpenIcon, S20.LockOpenIcon, S16.LockOpenIcon);

const PAD_BODY = "M7.6 5.5h8.8a4.9 4.9 0 0 1 4.8 3.95l1.05 5.35a3.05 3.05 0 0 1-5.35 2.5L15.2 15.2H8.8l-1.7 2.1a3.05 3.05 0 0 1-5.35-2.5L2.8 9.45A4.9 4.9 0 0 1 7.6 5.5Z";
const PAD_CONTROLS = "M7.75 8.5a.75.75 0 0 0-.75.75V10.5H5.75a.75.75 0 0 0 0 1.5H7v1.25a.75.75 0 0 0 1.5 0V12h1.25a.75.75 0 0 0 0-1.5H8.5V9.25a.75.75 0 0 0-.75-.75Zm8.5.25a1 1 0 1 0 0 2 1 1 0 0 0 0-2Zm-1.75 2.5a1 1 0 1 0 0 2 1 1 0 0 0 0-2Zm3.5 0a1 1 0 1 0 0 2 1 1 0 0 0 0-2Z";

type Cut = { grid: number; shape: ReactNode };

function drawn(large: Cut, mini = large, micro = large): Icon {
  return function DrawnIcon({ size = 24, fill: _fill, strokeWidth: _stroke, ...rest }: IconProps) {
    const px = typeof size === "number" ? size : 24;
    const cut = px <= 16 ? micro : px <= 20 ? mini : large;
    return (
      <svg viewBox={`0 0 ${cut.grid} ${cut.grid}`} width={iconLength(size)} height={iconLength(size)} fill="currentColor" aria-hidden {...rest}>
        {cut.shape}
      </svg>
    );
  };
}

export const Gamepad = drawn({ grid: 24, shape: <path fillRule="evenodd" d={PAD_BODY + PAD_CONTROLS} /> });

export function GamepadTwoTone({ size = 24, fill: _fill, strokeWidth: _stroke, ...rest }: IconProps) {
  return (
    <svg viewBox="0 0 24 24" width={iconLength(size)} height={iconLength(size)} fill="none" stroke="currentColor" aria-hidden {...rest}>
      <path d={PAD_BODY} fill="currentColor" fillOpacity={0.3} strokeWidth={1.7} strokeLinejoin="round" />
      <path d="M6.3 11h3.6M8.1 9.2v3.6" strokeWidth={1.7} strokeLinecap="round" />
      <circle cx="16.4" cy="9.9" r="1.15" fill="currentColor" stroke="none" />
      <circle cx="14.6" cy="12.2" r="1.15" fill="currentColor" stroke="none" />
    </svg>
  );
}

const PIN_24 = (
  <>
    <path d="M8.25 2.25h7.5a1.5 1.5 0 0 1 0 3h-7.5a1.5 1.5 0 0 1 0-3Z" />
    <path d="M9 4.5h6v5.25l3.97 3.53a1.5 1.5 0 0 1 .53 1.14v.08a.75.75 0 0 1-.75.75H5.25a.75.75 0 0 1-.75-.75v-.08a1.5 1.5 0 0 1 .53-1.14L9 9.75Z" />
    <path d="M11.25 15h1.5v5.25a.75.75 0 0 1-1.5 0Z" />
  </>
);
const PIN_20 = (
  <>
    <path d="M6.75 2h6.5a1.25 1.25 0 0 1 0 2.5h-6.5a1.25 1.25 0 0 1 0-2.5Z" />
    <path d="M7.5 4h5v4.25l3.25 2.9a1.5 1.5 0 0 1 .5 1.1.75.75 0 0 1-.75.75h-11a.75.75 0 0 1-.75-.75 1.5 1.5 0 0 1 .5-1.1l3.25-2.9Z" />
    <path d="M9.25 13h1.5v3.75a.75.75 0 0 1-1.5 0Z" />
  </>
);
const PIN_16 = (
  <>
    <path d="M5 1.5h6a1 1 0 0 1 0 2H5a1 1 0 0 1 0-2Z" />
    <path d="M6 3h4v3.5l2.6 2.3a1.2 1.2 0 0 1 .4.7.5.5 0 0 1-.5.5h-9a.5.5 0 0 1-.5-.5 1.2 1.2 0 0 1 .4-.7L6 6.5Z" />
    <path d="M7.25 10h1.5v3.75a.75.75 0 0 1-1.5 0Z" />
  </>
);
const tilted = (grid: number, shape: ReactNode, shift: number): Cut => ({
  grid,
  shape: <g transform={`translate(${-shift} ${shift}) rotate(45 ${grid / 2} ${grid / 2})`}>{shape}</g>,
});

export const Pin = drawn(tilted(24, PIN_24, 1.5), tilted(20, PIN_20, 1.25), tilted(16, PIN_16, 1));
export const Pinned = drawn({ grid: 24, shape: PIN_24 }, { grid: 20, shape: PIN_20 }, { grid: 16, shape: PIN_16 });

const lined = (shape: ReactNode): Icon =>
  drawn({
    grid: 24,
    shape: (
      <g fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round">
        {shape}
      </g>
    ),
  });

export const Cast = lined(
  <>
    <path d="M3 8.5V6.75A2.25 2.25 0 0 1 5.25 4.5h13.5A2.25 2.25 0 0 1 21 6.75v10.5a2.25 2.25 0 0 1-2.25 2.25H13" />
    <path d="M3 11.5a8 8 0 0 1 8 8" />
    <path d="M3 15a4.5 4.5 0 0 1 4.5 4.5" />
    <circle cx={3.5} cy={19} r={0.75} fill="currentColor" />
  </>,
);

const SCREEN = <rect x={2} y={4.5} width={20} height={15} rx={2.25} />;
export const CropFit = lined(<>{SCREEN}<rect x={5} y={9.5} width={14} height={5} rx={0.5} fill="currentColor" strokeWidth={0} /></>);
export const CropBars = lined(<>{SCREEN}<rect x={5} y={7.5} width={14} height={9} rx={0.75} fill="currentColor" strokeWidth={0} /></>);
export const CropFill = lined(<rect x={2} y={4.5} width={20} height={15} rx={2.25} fill="currentColor" />);
