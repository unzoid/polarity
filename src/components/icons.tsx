/**
 * The app's icon set: Heroicons, solid, under names that say what they're for.
 * Each takes a `size` in px and draws the cut Heroicons made for that size:
 * micro (16px grid) up to 16, mini (20px grid) up to 20, the 24px set above.
 * The few Heroicons lack are drawn below in their style.
 *
 * A number is px at the 16px root and is set in rem (`iconLength`), so an icon
 * grows with the type wherever the root is larger, as TV mode's is: the same
 * size on the desktop, in step with its label on a TV. A string is any CSS
 * length, used as given (an icon in a box that is itself sized in px).
 */
import {
  AdjustmentsHorizontalIcon as S16_AdjustmentsHorizontalIcon,
  ArrowDownCircleIcon as S16_ArrowDownCircleIcon,
  ArrowDownIcon as S16_ArrowDownIcon,
  ArrowDownOnSquareStackIcon as S16_ArrowDownOnSquareStackIcon,
  ArrowDownTrayIcon as S16_ArrowDownTrayIcon,
  ArrowLeftIcon as S16_ArrowLeftIcon,
  ArrowRightStartOnRectangleIcon as S16_ArrowRightStartOnRectangleIcon,
  ArrowsPointingInIcon as S16_ArrowsPointingInIcon,
  ArrowsPointingOutIcon as S16_ArrowsPointingOutIcon,
  ArrowsRightLeftIcon as S16_ArrowsRightLeftIcon,
  ArrowUpIcon as S16_ArrowUpIcon,
  ArrowUpOnSquareIcon as S16_ArrowUpOnSquareIcon,
  ArrowUpRightIcon as S16_ArrowUpRightIcon,
  ArrowUpTrayIcon as S16_ArrowUpTrayIcon,
  ArrowUturnLeftIcon as S16_ArrowUturnLeftIcon,
  BackspaceIcon as S16_BackspaceIcon,
  Bars2Icon as S16_Bars2Icon,
  BellIcon as S16_BellIcon,
  BoltIcon as S16_BoltIcon,
  BookmarkIcon as S16_BookmarkIcon,
  BuildingStorefrontIcon as S16_BuildingStorefrontIcon,
  CalendarDaysIcon as S16_CalendarDaysIcon,
  ChatBubbleBottomCenterTextIcon as S16_ChatBubbleBottomCenterTextIcon,
  ChatBubbleLeftEllipsisIcon as S16_ChatBubbleLeftEllipsisIcon,
  CheckCircleIcon as S16_CheckCircleIcon,
  CheckIcon as S16_CheckIcon,
  ChevronDownIcon as S16_ChevronDownIcon,
  ChevronLeftIcon as S16_ChevronLeftIcon,
  ChevronRightIcon as S16_ChevronRightIcon,
  ClockIcon as S16_ClockIcon,
  CloudIcon as S16_CloudIcon,
  Cog6ToothIcon as S16_Cog6ToothIcon,
  CommandLineIcon as S16_CommandLineIcon,
  ComputerDesktopIcon as S16_ComputerDesktopIcon,
  DocumentTextIcon as S16_DocumentTextIcon,
  EllipsisHorizontalIcon as S16_EllipsisHorizontalIcon,
  ExclamationCircleIcon as S16_ExclamationCircleIcon,
  ExclamationTriangleIcon as S16_ExclamationTriangleIcon,
  EyeSlashIcon as S16_EyeSlashIcon,
  FilmIcon as S16_FilmIcon,
  FireIcon as S16_FireIcon,
  FolderOpenIcon as S16_FolderOpenIcon,
  ForwardIcon as S16_ForwardIcon,
  GlobeAltIcon as S16_GlobeAltIcon,
  HomeIcon as S16_HomeIcon,
  InformationCircleIcon as S16_InformationCircleIcon,
  KeyIcon as S16_KeyIcon,
  LinkIcon as S16_LinkIcon,
  ListBulletIcon as S16_ListBulletIcon,
  LockClosedIcon as S16_LockClosedIcon,
  LockOpenIcon as S16_LockOpenIcon,
  MagnifyingGlassIcon as S16_MagnifyingGlassIcon,
  MinusIcon as S16_MinusIcon,
  MoonIcon as S16_MoonIcon,
  PaintBrushIcon as S16_PaintBrushIcon,
  PauseIcon as S16_PauseIcon,
  PencilIcon as S16_PencilIcon,
  PhotoIcon as S16_PhotoIcon,
  PlayCircleIcon as S16_PlayCircleIcon,
  PlayIcon as S16_PlayIcon,
  PlusIcon as S16_PlusIcon,
  PowerIcon as S16_PowerIcon,
  PuzzlePieceIcon as S16_PuzzlePieceIcon,
  QueueListIcon as S16_QueueListIcon,
  RectangleStackIcon as S16_RectangleStackIcon,
  SpeakerWaveIcon as S16_SpeakerWaveIcon,
  SpeakerXMarkIcon as S16_SpeakerXMarkIcon,
  Square2StackIcon as S16_Square2StackIcon,
  Squares2X2Icon as S16_Squares2X2Icon,
  StarIcon as S16_StarIcon,
  SunIcon as S16_SunIcon,
  TrashIcon as S16_TrashIcon,
  TvIcon as S16_TvIcon,
  UserCircleIcon as S16_UserCircleIcon,
  UserGroupIcon as S16_UserGroupIcon,
  UsersIcon as S16_UsersIcon,
  ViewColumnsIcon as S16_ViewColumnsIcon,
  XMarkIcon as S16_XMarkIcon,
} from "@heroicons/react/16/solid";
import {
  AdjustmentsHorizontalIcon as S20_AdjustmentsHorizontalIcon,
  ArrowDownCircleIcon as S20_ArrowDownCircleIcon,
  ArrowDownIcon as S20_ArrowDownIcon,
  ArrowDownOnSquareStackIcon as S20_ArrowDownOnSquareStackIcon,
  ArrowDownTrayIcon as S20_ArrowDownTrayIcon,
  ArrowLeftIcon as S20_ArrowLeftIcon,
  ArrowRightStartOnRectangleIcon as S20_ArrowRightStartOnRectangleIcon,
  ArrowsPointingInIcon as S20_ArrowsPointingInIcon,
  ArrowsPointingOutIcon as S20_ArrowsPointingOutIcon,
  ArrowsRightLeftIcon as S20_ArrowsRightLeftIcon,
  ArrowUpIcon as S20_ArrowUpIcon,
  ArrowUpOnSquareIcon as S20_ArrowUpOnSquareIcon,
  ArrowUpRightIcon as S20_ArrowUpRightIcon,
  ArrowUpTrayIcon as S20_ArrowUpTrayIcon,
  ArrowUturnLeftIcon as S20_ArrowUturnLeftIcon,
  BackspaceIcon as S20_BackspaceIcon,
  Bars2Icon as S20_Bars2Icon,
  BellIcon as S20_BellIcon,
  BoltIcon as S20_BoltIcon,
  BookmarkIcon as S20_BookmarkIcon,
  BuildingStorefrontIcon as S20_BuildingStorefrontIcon,
  CalendarDaysIcon as S20_CalendarDaysIcon,
  ChatBubbleBottomCenterTextIcon as S20_ChatBubbleBottomCenterTextIcon,
  ChatBubbleLeftEllipsisIcon as S20_ChatBubbleLeftEllipsisIcon,
  CheckCircleIcon as S20_CheckCircleIcon,
  CheckIcon as S20_CheckIcon,
  ChevronDownIcon as S20_ChevronDownIcon,
  ChevronLeftIcon as S20_ChevronLeftIcon,
  ChevronRightIcon as S20_ChevronRightIcon,
  ClockIcon as S20_ClockIcon,
  CloudIcon as S20_CloudIcon,
  Cog6ToothIcon as S20_Cog6ToothIcon,
  CommandLineIcon as S20_CommandLineIcon,
  ComputerDesktopIcon as S20_ComputerDesktopIcon,
  DocumentTextIcon as S20_DocumentTextIcon,
  EllipsisHorizontalIcon as S20_EllipsisHorizontalIcon,
  ExclamationCircleIcon as S20_ExclamationCircleIcon,
  ExclamationTriangleIcon as S20_ExclamationTriangleIcon,
  EyeSlashIcon as S20_EyeSlashIcon,
  FilmIcon as S20_FilmIcon,
  FireIcon as S20_FireIcon,
  FolderOpenIcon as S20_FolderOpenIcon,
  ForwardIcon as S20_ForwardIcon,
  GlobeAltIcon as S20_GlobeAltIcon,
  HomeIcon as S20_HomeIcon,
  InformationCircleIcon as S20_InformationCircleIcon,
  KeyIcon as S20_KeyIcon,
  LinkIcon as S20_LinkIcon,
  ListBulletIcon as S20_ListBulletIcon,
  LockClosedIcon as S20_LockClosedIcon,
  LockOpenIcon as S20_LockOpenIcon,
  MagnifyingGlassIcon as S20_MagnifyingGlassIcon,
  MinusIcon as S20_MinusIcon,
  MoonIcon as S20_MoonIcon,
  PaintBrushIcon as S20_PaintBrushIcon,
  PauseIcon as S20_PauseIcon,
  PencilIcon as S20_PencilIcon,
  PhotoIcon as S20_PhotoIcon,
  PlayCircleIcon as S20_PlayCircleIcon,
  PlayIcon as S20_PlayIcon,
  PlusIcon as S20_PlusIcon,
  PowerIcon as S20_PowerIcon,
  PuzzlePieceIcon as S20_PuzzlePieceIcon,
  QueueListIcon as S20_QueueListIcon,
  RectangleStackIcon as S20_RectangleStackIcon,
  SpeakerWaveIcon as S20_SpeakerWaveIcon,
  SpeakerXMarkIcon as S20_SpeakerXMarkIcon,
  Square2StackIcon as S20_Square2StackIcon,
  Squares2X2Icon as S20_Squares2X2Icon,
  StarIcon as S20_StarIcon,
  SunIcon as S20_SunIcon,
  TrashIcon as S20_TrashIcon,
  TvIcon as S20_TvIcon,
  UserCircleIcon as S20_UserCircleIcon,
  UserGroupIcon as S20_UserGroupIcon,
  UsersIcon as S20_UsersIcon,
  ViewColumnsIcon as S20_ViewColumnsIcon,
  XMarkIcon as S20_XMarkIcon,
} from "@heroicons/react/20/solid";
import {
  AdjustmentsHorizontalIcon as S24_AdjustmentsHorizontalIcon,
  ArrowDownCircleIcon as S24_ArrowDownCircleIcon,
  ArrowDownIcon as S24_ArrowDownIcon,
  ArrowDownOnSquareStackIcon as S24_ArrowDownOnSquareStackIcon,
  ArrowDownTrayIcon as S24_ArrowDownTrayIcon,
  ArrowLeftIcon as S24_ArrowLeftIcon,
  ArrowRightStartOnRectangleIcon as S24_ArrowRightStartOnRectangleIcon,
  ArrowsPointingInIcon as S24_ArrowsPointingInIcon,
  ArrowsPointingOutIcon as S24_ArrowsPointingOutIcon,
  ArrowsRightLeftIcon as S24_ArrowsRightLeftIcon,
  ArrowUpIcon as S24_ArrowUpIcon,
  ArrowUpOnSquareIcon as S24_ArrowUpOnSquareIcon,
  ArrowUpRightIcon as S24_ArrowUpRightIcon,
  ArrowUpTrayIcon as S24_ArrowUpTrayIcon,
  ArrowUturnLeftIcon as S24_ArrowUturnLeftIcon,
  BackspaceIcon as S24_BackspaceIcon,
  Bars2Icon as S24_Bars2Icon,
  BellIcon as S24_BellIcon,
  BoltIcon as S24_BoltIcon,
  BookmarkIcon as S24_BookmarkIcon,
  BuildingStorefrontIcon as S24_BuildingStorefrontIcon,
  CalendarDaysIcon as S24_CalendarDaysIcon,
  ChatBubbleBottomCenterTextIcon as S24_ChatBubbleBottomCenterTextIcon,
  ChatBubbleLeftEllipsisIcon as S24_ChatBubbleLeftEllipsisIcon,
  CheckCircleIcon as S24_CheckCircleIcon,
  CheckIcon as S24_CheckIcon,
  ChevronDownIcon as S24_ChevronDownIcon,
  ChevronLeftIcon as S24_ChevronLeftIcon,
  ChevronRightIcon as S24_ChevronRightIcon,
  ClockIcon as S24_ClockIcon,
  CloudIcon as S24_CloudIcon,
  Cog6ToothIcon as S24_Cog6ToothIcon,
  CommandLineIcon as S24_CommandLineIcon,
  ComputerDesktopIcon as S24_ComputerDesktopIcon,
  DocumentTextIcon as S24_DocumentTextIcon,
  EllipsisHorizontalIcon as S24_EllipsisHorizontalIcon,
  ExclamationCircleIcon as S24_ExclamationCircleIcon,
  ExclamationTriangleIcon as S24_ExclamationTriangleIcon,
  EyeSlashIcon as S24_EyeSlashIcon,
  FilmIcon as S24_FilmIcon,
  FireIcon as S24_FireIcon,
  FolderOpenIcon as S24_FolderOpenIcon,
  ForwardIcon as S24_ForwardIcon,
  GlobeAltIcon as S24_GlobeAltIcon,
  HomeIcon as S24_HomeIcon,
  InformationCircleIcon as S24_InformationCircleIcon,
  KeyIcon as S24_KeyIcon,
  LinkIcon as S24_LinkIcon,
  ListBulletIcon as S24_ListBulletIcon,
  LockClosedIcon as S24_LockClosedIcon,
  LockOpenIcon as S24_LockOpenIcon,
  MagnifyingGlassIcon as S24_MagnifyingGlassIcon,
  MinusIcon as S24_MinusIcon,
  MoonIcon as S24_MoonIcon,
  PaintBrushIcon as S24_PaintBrushIcon,
  PauseIcon as S24_PauseIcon,
  PencilIcon as S24_PencilIcon,
  PhotoIcon as S24_PhotoIcon,
  PlayCircleIcon as S24_PlayCircleIcon,
  PlayIcon as S24_PlayIcon,
  PlusIcon as S24_PlusIcon,
  PowerIcon as S24_PowerIcon,
  PuzzlePieceIcon as S24_PuzzlePieceIcon,
  QueueListIcon as S24_QueueListIcon,
  RectangleStackIcon as S24_RectangleStackIcon,
  SpeakerWaveIcon as S24_SpeakerWaveIcon,
  SpeakerXMarkIcon as S24_SpeakerXMarkIcon,
  Square2StackIcon as S24_Square2StackIcon,
  Squares2X2Icon as S24_Squares2X2Icon,
  StarIcon as S24_StarIcon,
  SunIcon as S24_SunIcon,
  TrashIcon as S24_TrashIcon,
  TvIcon as S24_TvIcon,
  UserCircleIcon as S24_UserCircleIcon,
  UserGroupIcon as S24_UserGroupIcon,
  UsersIcon as S24_UsersIcon,
  ViewColumnsIcon as S24_ViewColumnsIcon,
  XMarkIcon as S24_XMarkIcon,
} from "@heroicons/react/24/solid";
import type { ComponentType, ReactNode, SVGProps } from "react";

type HeroIcon = ComponentType<SVGProps<SVGSVGElement>>;
export type IconProps = Omit<SVGProps<SVGSVGElement>, "ref"> & { size?: number | string };
export type Icon = ComponentType<IconProps>;

/** An icon's `size` as the length its svg is drawn at: px at the 16px root, in rem; a string as given. */
export const iconLength = (size: number | string) => (typeof size === "number" ? `${size / 16}rem` : size);

function icon(large: HeroIcon, mini: HeroIcon, micro: HeroIcon, opticalX?: string): Icon {
  // `fill` and `strokeWidth` are accepted for call-site compatibility; solid
  // icons are filled shapes, so neither applies.
  function AppIcon({ size = 24, fill: _fill, strokeWidth: _stroke, style, ...rest }: IconProps) {
    const px = typeof size === "number" ? size : 24;
    const Cut = px <= 16 ? micro : px <= 20 ? mini : large;
    const length = iconLength(size);
    const mergedStyle = opticalX
      ? { ...style, transform: style?.transform ? `${style.transform} translateX(${opticalX})` : `translateX(${opticalX})` }
      : style;
    return <Cut width={length} height={length} style={mergedStyle} aria-hidden {...rest} />;
  }
  return AppIcon;
}

export const AlertCircle = icon(S24_ExclamationCircleIcon, S20_ExclamationCircleIcon, S16_ExclamationCircleIcon);
export const ArrowDown = icon(S24_ArrowDownIcon, S20_ArrowDownIcon, S16_ArrowDownIcon);
export const ArrowUp = icon(S24_ArrowUpIcon, S20_ArrowUpIcon, S16_ArrowUpIcon);
export const ArrowUpRight = icon(S24_ArrowUpRightIcon, S20_ArrowUpRightIcon, S16_ArrowUpRightIcon);
export const ArrowLeft = icon(S24_ArrowLeftIcon, S20_ArrowLeftIcon, S16_ArrowLeftIcon);
export const Backspace = icon(S24_BackspaceIcon, S20_BackspaceIcon, S16_BackspaceIcon);
export const Captions = icon(S24_ChatBubbleBottomCenterTextIcon, S20_ChatBubbleBottomCenterTextIcon, S16_ChatBubbleBottomCenterTextIcon);
export const Check = icon(S24_CheckIcon, S20_CheckIcon, S16_CheckIcon);
/** Select every item in a list (Continue Watching's selection). */
export const CheckAll = icon(S24_CheckCircleIcon, S20_CheckCircleIcon, S16_CheckCircleIcon);
export const ChevronDown = icon(S24_ChevronDownIcon, S20_ChevronDownIcon, S16_ChevronDownIcon);
export const ChevronLeft = icon(S24_ChevronLeftIcon, S20_ChevronLeftIcon, S16_ChevronLeftIcon, "-3.5%");
export const ChevronRight = icon(S24_ChevronRightIcon, S20_ChevronRightIcon, S16_ChevronRightIcon, "3.5%");
export const Close = icon(S24_XMarkIcon, S20_XMarkIcon, S16_XMarkIcon);
export const Copy = icon(S24_Square2StackIcon, S20_Square2StackIcon, S16_Square2StackIcon);
export const LinkIcon = icon(S24_LinkIcon, S20_LinkIcon, S16_LinkIcon);
export const Share = icon(S24_ArrowUpOnSquareIcon, S20_ArrowUpOnSquareIcon, S16_ArrowUpOnSquareIcon);
export const LogIcon = icon(S24_DocumentTextIcon, S20_DocumentTextIcon, S16_DocumentTextIcon);
export const Controls = icon(S24_CommandLineIcon, S20_CommandLineIcon, S16_CommandLineIcon);
export const Desktop = icon(S24_ComputerDesktopIcon, S20_ComputerDesktopIcon, S16_ComputerDesktopIcon);
export const Bell = icon(S24_BellIcon, S20_BellIcon, S16_BellIcon);
export const Edit = icon(S24_PencilIcon, S20_PencilIcon, S16_PencilIcon);
export const Episodes = icon(S24_RectangleStackIcon, S20_RectangleStackIcon, S16_RectangleStackIcon);
export const ExitFullscreen = icon(S24_ArrowsPointingInIcon, S20_ArrowsPointingInIcon, S16_ArrowsPointingInIcon);
export const Fullscreen = icon(S24_ArrowsPointingOutIcon, S20_ArrowsPointingOutIcon, S16_ArrowsPointingOutIcon);
export const Grid = icon(S24_Squares2X2Icon, S20_Squares2X2Icon, S16_Squares2X2Icon);
/** A handle to drag a row by (the order of installed add-ons). */
export const Grip = icon(S24_Bars2Icon, S20_Bars2Icon, S16_Bars2Icon);
export const Hidden = icon(S24_EyeSlashIcon, S20_EyeSlashIcon, S16_EyeSlashIcon);
export const Info = icon(S24_InformationCircleIcon, S20_InformationCircleIcon, S16_InformationCircleIcon);
export const Download = icon(S24_ArrowDownTrayIcon, S20_ArrowDownTrayIcon, S16_ArrowDownTrayIcon);
/** A whole season or show at once (BatchDownload), set apart from one episode's Download. */
export const DownloadAll = icon(S24_ArrowDownOnSquareStackIcon, S20_ArrowDownOnSquareStackIcon, S16_ArrowDownOnSquareStackIcon);
export const Instant = icon(S24_BoltIcon, S20_BoltIcon, S16_BoltIcon);
export const Key = icon(S24_KeyIcon, S20_KeyIcon, S16_KeyIcon);
export const LayoutList = icon(S24_ListBulletIcon, S20_ListBulletIcon, S16_ListBulletIcon);
export const LayoutRow = icon(S24_ViewColumnsIcon, S20_ViewColumnsIcon, S16_ViewColumnsIcon);
export const Lock = icon(S24_LockClosedIcon, S20_LockClosedIcon, S16_LockClosedIcon);
export const Minus = icon(S24_MinusIcon, S20_MinusIcon, S16_MinusIcon);
export const Moon = icon(S24_MoonIcon, S20_MoonIcon, S16_MoonIcon);
// Shuffle: episodes in random order.
export const Shuffle = icon(S24_ArrowsRightLeftIcon, S20_ArrowsRightLeftIcon, S16_ArrowsRightLeftIcon);
export const Feedback = icon(S24_ChatBubbleLeftEllipsisIcon, S20_ChatBubbleLeftEllipsisIcon, S16_ChatBubbleLeftEllipsisIcon);
export const More = icon(S24_EllipsisHorizontalIcon, S20_EllipsisHorizontalIcon, S16_EllipsisHorizontalIcon);
export const Warning = icon(S24_ExclamationTriangleIcon, S20_ExclamationTriangleIcon, S16_ExclamationTriangleIcon);
export const Pause = icon(S24_PauseIcon, S20_PauseIcon, S16_PauseIcon);
export const Picture = icon(S24_PhotoIcon, S20_PhotoIcon, S16_PhotoIcon);
export const PlaylistIcon = icon(S24_ListBulletIcon, S20_ListBulletIcon, S16_ListBulletIcon);
export const Play = icon(S24_PlayIcon, S20_PlayIcon, S16_PlayIcon, "7%");
export const Plus = icon(S24_PlusIcon, S20_PlusIcon, S16_PlusIcon);
export const Power = icon(S24_PowerIcon, S20_PowerIcon, S16_PowerIcon);
export const Profile = icon(S24_UserCircleIcon, S20_UserCircleIcon, S16_UserCircleIcon);
export const Puzzle = icon(S24_PuzzlePieceIcon, S20_PuzzlePieceIcon, S16_PuzzlePieceIcon);
export const Reset = icon(S24_ArrowUturnLeftIcon, S20_ArrowUturnLeftIcon, S16_ArrowUturnLeftIcon);
export const Search = icon(S24_MagnifyingGlassIcon, S20_MagnifyingGlassIcon, S16_MagnifyingGlassIcon);
export const Services = icon(S24_CloudIcon, S20_CloudIcon, S16_CloudIcon);
export const Settings = icon(S24_Cog6ToothIcon, S20_Cog6ToothIcon, S16_Cog6ToothIcon);
export const SignOut = icon(S24_ArrowRightStartOnRectangleIcon, S20_ArrowRightStartOnRectangleIcon, S16_ArrowRightStartOnRectangleIcon);
export const Store = icon(S24_BuildingStorefrontIcon, S20_BuildingStorefrontIcon, S16_BuildingStorefrontIcon);
export const Star = icon(S24_StarIcon, S20_StarIcon, S16_StarIcon);
export const OpenFile = icon(S24_ArrowUpTrayIcon, S20_ArrowUpTrayIcon, S16_ArrowUpTrayIcon);
export const Folder = icon(S24_FolderOpenIcon, S20_FolderOpenIcon, S16_FolderOpenIcon);
export const Bookmark = icon(S24_BookmarkIcon, S20_BookmarkIcon, S16_BookmarkIcon);
export const Calendar = icon(S24_CalendarDaysIcon, S20_CalendarDaysIcon, S16_CalendarDaysIcon);
export const SkipForward = icon(S24_ForwardIcon, S20_ForwardIcon, S16_ForwardIcon);
export const Sources = icon(S24_QueueListIcon, S20_QueueListIcon, S16_QueueListIcon);
export const Speed = icon(S24_ClockIcon, S20_ClockIcon, S16_ClockIcon);
export const Trash = icon(S24_TrashIcon, S20_TrashIcon, S16_TrashIcon);
export const Trailer = icon(S24_FilmIcon, S20_FilmIcon, S16_FilmIcon);
// Also AirPlay's: sending what plays to a TV (not Apple's own glyph).
export const Tv = icon(S24_TvIcon, S20_TvIcon, S16_TvIcon);
export const Filters = icon(S24_AdjustmentsHorizontalIcon, S20_AdjustmentsHorizontalIcon, S16_AdjustmentsHorizontalIcon);
export const Fire = icon(S24_FireIcon, S20_FireIcon, S16_FireIcon);
export const Watched = icon(S24_CheckCircleIcon, S20_CheckCircleIcon, S16_CheckCircleIcon);
export const Users = icon(S24_UsersIcon, S20_UsersIcon, S16_UsersIcon);
export const WatchParty = icon(S24_UserGroupIcon, S20_UserGroupIcon, S16_UserGroupIcon);
export const Volume = icon(S24_SpeakerWaveIcon, S20_SpeakerWaveIcon, S16_SpeakerWaveIcon);

export const PlayCircle = icon(S24_PlayCircleIcon, S20_PlayCircleIcon, S16_PlayCircleIcon);

export const Clock = icon(S24_ClockIcon, S20_ClockIcon, S16_ClockIcon);

export const DownloadCircle = icon(S24_ArrowDownCircleIcon, S20_ArrowDownCircleIcon, S16_ArrowDownCircleIcon);

export const Adjustments = icon(S24_AdjustmentsHorizontalIcon, S20_AdjustmentsHorizontalIcon, S16_AdjustmentsHorizontalIcon);

export const Globe = icon(S24_GlobeAltIcon, S20_GlobeAltIcon, S16_GlobeAltIcon);

export const PaintBrush = icon(S24_PaintBrushIcon, S20_PaintBrushIcon, S16_PaintBrushIcon);

export const Home = icon(S24_HomeIcon, S20_HomeIcon, S16_HomeIcon);
export const VolumeMuted = icon(S24_SpeakerXMarkIcon, S20_SpeakerXMarkIcon, S16_SpeakerXMarkIcon);
// The screen's brightness (the player's swipe on the left half).
export const Brightness = icon(S24_SunIcon, S20_SunIcon, S16_SunIcon);
export const Unlock = icon(S24_LockOpenIcon, S20_LockOpenIcon, S16_LockOpenIcon);

// The controller's body, and its D-pad and buttons (holes in the solid glyph, shapes of their own in the two-tone one).
const PAD_BODY =
  "M7.6 5.5h8.8a4.9 4.9 0 0 1 4.8 3.95l1.05 5.35a3.05 3.05 0 0 1-5.35 2.5L15.2 15.2H8.8l-1.7 2.1a3.05 3.05 0 0 1-5.35-2.5L2.8 9.45A4.9 4.9 0 0 1 7.6 5.5Z";
const PAD_CONTROLS =
  "M7.75 8.5a.75.75 0 0 0-.75.75V10.5H5.75a.75.75 0 0 0 0 1.5H7v1.25a.75.75 0 0 0 1.5 0V12h1.25a.75.75 0 0 0 0-1.5H8.5V9.25a.75.75 0 0 0-.75-.75Zm8.5.25a1 1 0 1 0 0 2 1 1 0 0 0 0-2Zm-1.75 2.5a1 1 0 1 0 0 2 1 1 0 0 0 0-2Zm3.5 0a1 1 0 1 0 0 2 1 1 0 0 0 0-2Z";

/** A game controller, drawn solid to sit with the Heroicons (which have none). */
export function Gamepad({ size = 24, fill: _fill, strokeWidth: _stroke, ...rest }: IconProps) {
  return (
    <svg viewBox="0 0 24 24" width={iconLength(size)} height={iconLength(size)} fill="currentColor" aria-hidden {...rest}>
      <path fillRule="evenodd" d={PAD_BODY + PAD_CONTROLS} />
    </svg>
  );
}

/**
 * The controller in two tones, as Apple draws the devices in its Batteries widget: a solid outline, the inside a
 * toned-down fill of the same colour, the D-pad and buttons solid. For a big glyph that's the subject (the
 * controller notice).
 */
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

/** One cut of an icon drawn for the app: its grid (24, 20 or 16) and its filled shapes. */
type Cut = { grid: number; shape: ReactNode };

/** An icon Heroicons lacks, drawn solid in their style with a cut for each size, picked as `icon()` picks. */
function drawn(large: Cut, mini: Cut, micro: Cut): Icon {
  function DrawnIcon({ size = 24, fill: _fill, strokeWidth: _stroke, ...rest }: IconProps) {
    const px = typeof size === "number" ? size : 24;
    const cut = px <= 16 ? micro : px <= 20 ? mini : large;
    return (
      <svg viewBox={`0 0 ${cut.grid} ${cut.grid}`} width={iconLength(size)} height={iconLength(size)} fill="currentColor" aria-hidden {...rest}>
        {cut.shape}
      </svg>
    );
  }
  return DrawnIcon;
}

// A pushpin, upright: its cap, the body flaring to a collar, the needle. Each grid has its own proportions.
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
// Tilted a quarter turn to the right, moved down and left by `shift` so the tilted shape sits in the middle of its grid.
const tilted = (grid: number, shape: ReactNode, shift: number): Cut => ({
  grid,
  shape: <g transform={`translate(${-shift} ${shift}) rotate(45 ${grid / 2} ${grid / 2})`}>{shape}</g>,
});

/** The player's Pin window (#266) while the window isn't pinned: a pushpin at rest, tilted. */
export const Pin = drawn(tilted(24, PIN_24, 1.5), tilted(20, PIN_20, 1.25), tilted(16, PIN_16, 1));
/** The player's Pin window once the window is pinned: the pushpin upright, pushed in. */
export const Pinned = drawn({ grid: 24, shape: PIN_24 }, { grid: 20, shape: PIN_20 }, { grid: 16, shape: PIN_16 });

/** One shape on the 24 grid for every size: line-drawn, at a weight that sits with the solid icons. */
const lined = (shape: ReactNode): Icon => {
  const cut = {
    grid: 24,
    shape: (
      <g fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round">
        {shape}
      </g>
    ),
  };
  return drawn(cut, cut, cut);
};

/** Cast to a TV on the network (#443): a screen whose bottom-left corner gives way to the signal. */
export const Cast = lined(
  <>
    <path d="M3 8.5V6.75A2.25 2.25 0 0 1 5.25 4.5h13.5A2.25 2.25 0 0 1 21 6.75v10.5a2.25 2.25 0 0 1-2.25 2.25H13" />
    <path d="M3 11.5a8 8 0 0 1 8 8" />
    <path d="M3 15a4.5 4.5 0 0 1 4.5 4.5" />
    <circle cx={3.5} cy={19} r={0.75} fill="currentColor" />
  </>,
);

// The player's crop modes on desktop (#183), each showing itself: the screen, and the picture in it.
const SCREEN = <rect x={2} y={4.5} width={20} height={15} rx={2.25} />;
/** Fit: the whole picture, with room above and below it. */
export const CropFit = lined(
  <>
    {SCREEN}
    <rect x={5} y={9.5} width={14} height={5} rx={0.5} fill="currentColor" strokeWidth={0} />
  </>,
);
/** Crop black bars: the picture's own bars cut away, so it fills the screen. */
export const CropBars = lined(
  <>
    {SCREEN}
    <rect x={5} y={7.5} width={14} height={9} rx={0.75} fill="currentColor" strokeWidth={0} />
  </>,
);
/** Fill window: the picture covers the screen, edge to edge. */
export const CropFill = lined(<rect x={2} y={4.5} width={20} height={15} rx={2.25} fill="currentColor" />);
