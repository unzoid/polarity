/**
 * The app's icon set: Heroicons, solid, under names that say what they're for.
 * Each takes a `size` in px and draws the cut Heroicons made for that size:
 * micro (16px grid) up to 16, mini (20px grid) up to 20, the 24px set above.
 * The few Heroicons lack are drawn below in their style.
 *
 * Direct subpath imports avoid pulling all 900+ unused Heroicon modules through
 * the barrel indices during dev and build, and `/*#__PURE__*\/` annotations let
 * the bundler drop any unused icon export cleanly.
 *
 * A number is px at the 16px root and is set in rem (`iconLength`), so an icon
 * grows with the type wherever the root is larger, as TV mode's is: the same
 * size on the desktop, in step with its label on a TV. A string is any CSS
 * length, used as given (an icon in a box that is itself sized in px).
 */
import S16_AdjustmentsHorizontalIcon from "@heroicons/react/16/solid/AdjustmentsHorizontalIcon";
import S16_ArrowDownCircleIcon from "@heroicons/react/16/solid/ArrowDownCircleIcon";
import S16_ArrowDownIcon from "@heroicons/react/16/solid/ArrowDownIcon";
import S16_ArrowDownOnSquareStackIcon from "@heroicons/react/16/solid/ArrowDownOnSquareStackIcon";
import S16_ArrowDownTrayIcon from "@heroicons/react/16/solid/ArrowDownTrayIcon";
import S16_ArrowLeftIcon from "@heroicons/react/16/solid/ArrowLeftIcon";
import S16_ArrowRightStartOnRectangleIcon from "@heroicons/react/16/solid/ArrowRightStartOnRectangleIcon";
import S16_ArrowsPointingInIcon from "@heroicons/react/16/solid/ArrowsPointingInIcon";
import S16_ArrowsPointingOutIcon from "@heroicons/react/16/solid/ArrowsPointingOutIcon";
import S16_ArrowsRightLeftIcon from "@heroicons/react/16/solid/ArrowsRightLeftIcon";
import S16_ArrowUpIcon from "@heroicons/react/16/solid/ArrowUpIcon";
import S16_ArrowUpOnSquareIcon from "@heroicons/react/16/solid/ArrowUpOnSquareIcon";
import S16_ArrowUpRightIcon from "@heroicons/react/16/solid/ArrowUpRightIcon";
import S16_ArrowUpTrayIcon from "@heroicons/react/16/solid/ArrowUpTrayIcon";
import S16_ArrowUturnLeftIcon from "@heroicons/react/16/solid/ArrowUturnLeftIcon";
import S16_BackspaceIcon from "@heroicons/react/16/solid/BackspaceIcon";
import S16_Bars2Icon from "@heroicons/react/16/solid/Bars2Icon";
import S16_BellIcon from "@heroicons/react/16/solid/BellIcon";
import S16_BoltIcon from "@heroicons/react/16/solid/BoltIcon";
import S16_BookmarkIcon from "@heroicons/react/16/solid/BookmarkIcon";
import S16_BuildingStorefrontIcon from "@heroicons/react/16/solid/BuildingStorefrontIcon";
import S16_CalendarDaysIcon from "@heroicons/react/16/solid/CalendarDaysIcon";
import S16_ChatBubbleBottomCenterTextIcon from "@heroicons/react/16/solid/ChatBubbleBottomCenterTextIcon";
import S16_ChatBubbleLeftEllipsisIcon from "@heroicons/react/16/solid/ChatBubbleLeftEllipsisIcon";
import S16_CheckCircleIcon from "@heroicons/react/16/solid/CheckCircleIcon";
import S16_CheckIcon from "@heroicons/react/16/solid/CheckIcon";
import S16_ChevronDownIcon from "@heroicons/react/16/solid/ChevronDownIcon";
import S16_ChevronLeftIcon from "@heroicons/react/16/solid/ChevronLeftIcon";
import S16_ChevronRightIcon from "@heroicons/react/16/solid/ChevronRightIcon";
import S16_ClockIcon from "@heroicons/react/16/solid/ClockIcon";
import S16_CloudIcon from "@heroicons/react/16/solid/CloudIcon";
import S16_Cog6ToothIcon from "@heroicons/react/16/solid/Cog6ToothIcon";
import S16_CommandLineIcon from "@heroicons/react/16/solid/CommandLineIcon";
import S16_ComputerDesktopIcon from "@heroicons/react/16/solid/ComputerDesktopIcon";
import S16_DocumentTextIcon from "@heroicons/react/16/solid/DocumentTextIcon";
import S16_EllipsisHorizontalIcon from "@heroicons/react/16/solid/EllipsisHorizontalIcon";
import S16_ExclamationCircleIcon from "@heroicons/react/16/solid/ExclamationCircleIcon";
import S16_ExclamationTriangleIcon from "@heroicons/react/16/solid/ExclamationTriangleIcon";
import S16_EyeSlashIcon from "@heroicons/react/16/solid/EyeSlashIcon";
import S16_FilmIcon from "@heroicons/react/16/solid/FilmIcon";
import S16_FireIcon from "@heroicons/react/16/solid/FireIcon";
import S16_FolderOpenIcon from "@heroicons/react/16/solid/FolderOpenIcon";
import S16_ForwardIcon from "@heroicons/react/16/solid/ForwardIcon";
import S16_GlobeAltIcon from "@heroicons/react/16/solid/GlobeAltIcon";
import S16_HomeIcon from "@heroicons/react/16/solid/HomeIcon";
import S16_InformationCircleIcon from "@heroicons/react/16/solid/InformationCircleIcon";
import S16_KeyIcon from "@heroicons/react/16/solid/KeyIcon";
import S16_LinkIcon from "@heroicons/react/16/solid/LinkIcon";
import S16_ListBulletIcon from "@heroicons/react/16/solid/ListBulletIcon";
import S16_LockClosedIcon from "@heroicons/react/16/solid/LockClosedIcon";
import S16_LockOpenIcon from "@heroicons/react/16/solid/LockOpenIcon";
import S16_MagnifyingGlassIcon from "@heroicons/react/16/solid/MagnifyingGlassIcon";
import S16_MinusIcon from "@heroicons/react/16/solid/MinusIcon";
import S16_MoonIcon from "@heroicons/react/16/solid/MoonIcon";
import S16_PaintBrushIcon from "@heroicons/react/16/solid/PaintBrushIcon";
import S16_PauseIcon from "@heroicons/react/16/solid/PauseIcon";
import S16_PencilIcon from "@heroicons/react/16/solid/PencilIcon";
import S16_PhotoIcon from "@heroicons/react/16/solid/PhotoIcon";
import S16_PlayCircleIcon from "@heroicons/react/16/solid/PlayCircleIcon";
import S16_PlayIcon from "@heroicons/react/16/solid/PlayIcon";
import S16_PlusIcon from "@heroicons/react/16/solid/PlusIcon";
import S16_PowerIcon from "@heroicons/react/16/solid/PowerIcon";
import S16_PuzzlePieceIcon from "@heroicons/react/16/solid/PuzzlePieceIcon";
import S16_QueueListIcon from "@heroicons/react/16/solid/QueueListIcon";
import S16_RectangleStackIcon from "@heroicons/react/16/solid/RectangleStackIcon";
import S16_SpeakerWaveIcon from "@heroicons/react/16/solid/SpeakerWaveIcon";
import S16_SpeakerXMarkIcon from "@heroicons/react/16/solid/SpeakerXMarkIcon";
import S16_Square2StackIcon from "@heroicons/react/16/solid/Square2StackIcon";
import S16_Squares2X2Icon from "@heroicons/react/16/solid/Squares2X2Icon";
import S16_StarIcon from "@heroicons/react/16/solid/StarIcon";
import S16_SunIcon from "@heroicons/react/16/solid/SunIcon";
import S16_TrashIcon from "@heroicons/react/16/solid/TrashIcon";
import S16_TvIcon from "@heroicons/react/16/solid/TvIcon";
import S16_UserCircleIcon from "@heroicons/react/16/solid/UserCircleIcon";
import S16_UserGroupIcon from "@heroicons/react/16/solid/UserGroupIcon";
import S16_UsersIcon from "@heroicons/react/16/solid/UsersIcon";
import S16_ViewColumnsIcon from "@heroicons/react/16/solid/ViewColumnsIcon";
import S16_XMarkIcon from "@heroicons/react/16/solid/XMarkIcon";

import S20_AdjustmentsHorizontalIcon from "@heroicons/react/20/solid/AdjustmentsHorizontalIcon";
import S20_ArrowDownCircleIcon from "@heroicons/react/20/solid/ArrowDownCircleIcon";
import S20_ArrowDownIcon from "@heroicons/react/20/solid/ArrowDownIcon";
import S20_ArrowDownOnSquareStackIcon from "@heroicons/react/20/solid/ArrowDownOnSquareStackIcon";
import S20_ArrowDownTrayIcon from "@heroicons/react/20/solid/ArrowDownTrayIcon";
import S20_ArrowLeftIcon from "@heroicons/react/20/solid/ArrowLeftIcon";
import S20_ArrowRightStartOnRectangleIcon from "@heroicons/react/20/solid/ArrowRightStartOnRectangleIcon";
import S20_ArrowsPointingInIcon from "@heroicons/react/20/solid/ArrowsPointingInIcon";
import S20_ArrowsPointingOutIcon from "@heroicons/react/20/solid/ArrowsPointingOutIcon";
import S20_ArrowsRightLeftIcon from "@heroicons/react/20/solid/ArrowsRightLeftIcon";
import S20_ArrowUpIcon from "@heroicons/react/20/solid/ArrowUpIcon";
import S20_ArrowUpOnSquareIcon from "@heroicons/react/20/solid/ArrowUpOnSquareIcon";
import S20_ArrowUpRightIcon from "@heroicons/react/20/solid/ArrowUpRightIcon";
import S20_ArrowUpTrayIcon from "@heroicons/react/20/solid/ArrowUpTrayIcon";
import S20_ArrowUturnLeftIcon from "@heroicons/react/20/solid/ArrowUturnLeftIcon";
import S20_BackspaceIcon from "@heroicons/react/20/solid/BackspaceIcon";
import S20_Bars2Icon from "@heroicons/react/20/solid/Bars2Icon";
import S20_BellIcon from "@heroicons/react/20/solid/BellIcon";
import S20_BoltIcon from "@heroicons/react/20/solid/BoltIcon";
import S20_BookmarkIcon from "@heroicons/react/20/solid/BookmarkIcon";
import S20_BuildingStorefrontIcon from "@heroicons/react/20/solid/BuildingStorefrontIcon";
import S20_CalendarDaysIcon from "@heroicons/react/20/solid/CalendarDaysIcon";
import S20_ChatBubbleBottomCenterTextIcon from "@heroicons/react/20/solid/ChatBubbleBottomCenterTextIcon";
import S20_ChatBubbleLeftEllipsisIcon from "@heroicons/react/20/solid/ChatBubbleLeftEllipsisIcon";
import S20_CheckCircleIcon from "@heroicons/react/20/solid/CheckCircleIcon";
import S20_CheckIcon from "@heroicons/react/20/solid/CheckIcon";
import S20_ChevronDownIcon from "@heroicons/react/20/solid/ChevronDownIcon";
import S20_ChevronLeftIcon from "@heroicons/react/20/solid/ChevronLeftIcon";
import S20_ChevronRightIcon from "@heroicons/react/20/solid/ChevronRightIcon";
import S20_ClockIcon from "@heroicons/react/20/solid/ClockIcon";
import S20_CloudIcon from "@heroicons/react/20/solid/CloudIcon";
import S20_Cog6ToothIcon from "@heroicons/react/20/solid/Cog6ToothIcon";
import S20_CommandLineIcon from "@heroicons/react/20/solid/CommandLineIcon";
import S20_ComputerDesktopIcon from "@heroicons/react/20/solid/ComputerDesktopIcon";
import S20_DocumentTextIcon from "@heroicons/react/20/solid/DocumentTextIcon";
import S20_EllipsisHorizontalIcon from "@heroicons/react/20/solid/EllipsisHorizontalIcon";
import S20_ExclamationCircleIcon from "@heroicons/react/20/solid/ExclamationCircleIcon";
import S20_ExclamationTriangleIcon from "@heroicons/react/20/solid/ExclamationTriangleIcon";
import S20_EyeSlashIcon from "@heroicons/react/20/solid/EyeSlashIcon";
import S20_FilmIcon from "@heroicons/react/20/solid/FilmIcon";
import S20_FireIcon from "@heroicons/react/20/solid/FireIcon";
import S20_FolderOpenIcon from "@heroicons/react/20/solid/FolderOpenIcon";
import S20_ForwardIcon from "@heroicons/react/20/solid/ForwardIcon";
import S20_GlobeAltIcon from "@heroicons/react/20/solid/GlobeAltIcon";
import S20_HomeIcon from "@heroicons/react/20/solid/HomeIcon";
import S20_InformationCircleIcon from "@heroicons/react/20/solid/InformationCircleIcon";
import S20_KeyIcon from "@heroicons/react/20/solid/KeyIcon";
import S20_LinkIcon from "@heroicons/react/20/solid/LinkIcon";
import S20_ListBulletIcon from "@heroicons/react/20/solid/ListBulletIcon";
import S20_LockClosedIcon from "@heroicons/react/20/solid/LockClosedIcon";
import S20_LockOpenIcon from "@heroicons/react/20/solid/LockOpenIcon";
import S20_MagnifyingGlassIcon from "@heroicons/react/20/solid/MagnifyingGlassIcon";
import S20_MinusIcon from "@heroicons/react/20/solid/MinusIcon";
import S20_MoonIcon from "@heroicons/react/20/solid/MoonIcon";
import S20_PaintBrushIcon from "@heroicons/react/20/solid/PaintBrushIcon";
import S20_PauseIcon from "@heroicons/react/20/solid/PauseIcon";
import S20_PencilIcon from "@heroicons/react/20/solid/PencilIcon";
import S20_PhotoIcon from "@heroicons/react/20/solid/PhotoIcon";
import S20_PlayCircleIcon from "@heroicons/react/20/solid/PlayCircleIcon";
import S20_PlayIcon from "@heroicons/react/20/solid/PlayIcon";
import S20_PlusIcon from "@heroicons/react/20/solid/PlusIcon";
import S20_PowerIcon from "@heroicons/react/20/solid/PowerIcon";
import S20_PuzzlePieceIcon from "@heroicons/react/20/solid/PuzzlePieceIcon";
import S20_QueueListIcon from "@heroicons/react/20/solid/QueueListIcon";
import S20_RectangleStackIcon from "@heroicons/react/20/solid/RectangleStackIcon";
import S20_SpeakerWaveIcon from "@heroicons/react/20/solid/SpeakerWaveIcon";
import S20_SpeakerXMarkIcon from "@heroicons/react/20/solid/SpeakerXMarkIcon";
import S20_Square2StackIcon from "@heroicons/react/20/solid/Square2StackIcon";
import S20_Squares2X2Icon from "@heroicons/react/20/solid/Squares2X2Icon";
import S20_StarIcon from "@heroicons/react/20/solid/StarIcon";
import S20_SunIcon from "@heroicons/react/20/solid/SunIcon";
import S20_TrashIcon from "@heroicons/react/20/solid/TrashIcon";
import S20_TvIcon from "@heroicons/react/20/solid/TvIcon";
import S20_UserCircleIcon from "@heroicons/react/20/solid/UserCircleIcon";
import S20_UserGroupIcon from "@heroicons/react/20/solid/UserGroupIcon";
import S20_UsersIcon from "@heroicons/react/20/solid/UsersIcon";
import S20_ViewColumnsIcon from "@heroicons/react/20/solid/ViewColumnsIcon";
import S20_XMarkIcon from "@heroicons/react/20/solid/XMarkIcon";

import S24_AdjustmentsHorizontalIcon from "@heroicons/react/24/solid/AdjustmentsHorizontalIcon";
import S24_ArrowDownCircleIcon from "@heroicons/react/24/solid/ArrowDownCircleIcon";
import S24_ArrowDownIcon from "@heroicons/react/24/solid/ArrowDownIcon";
import S24_ArrowDownOnSquareStackIcon from "@heroicons/react/24/solid/ArrowDownOnSquareStackIcon";
import S24_ArrowDownTrayIcon from "@heroicons/react/24/solid/ArrowDownTrayIcon";
import S24_ArrowLeftIcon from "@heroicons/react/24/solid/ArrowLeftIcon";
import S24_ArrowRightStartOnRectangleIcon from "@heroicons/react/24/solid/ArrowRightStartOnRectangleIcon";
import S24_ArrowsPointingInIcon from "@heroicons/react/24/solid/ArrowsPointingInIcon";
import S24_ArrowsPointingOutIcon from "@heroicons/react/24/solid/ArrowsPointingOutIcon";
import S24_ArrowsRightLeftIcon from "@heroicons/react/24/solid/ArrowsRightLeftIcon";
import S24_ArrowUpIcon from "@heroicons/react/24/solid/ArrowUpIcon";
import S24_ArrowUpOnSquareIcon from "@heroicons/react/24/solid/ArrowUpOnSquareIcon";
import S24_ArrowUpRightIcon from "@heroicons/react/24/solid/ArrowUpRightIcon";
import S24_ArrowUpTrayIcon from "@heroicons/react/24/solid/ArrowUpTrayIcon";
import S24_ArrowUturnLeftIcon from "@heroicons/react/24/solid/ArrowUturnLeftIcon";
import S24_BackspaceIcon from "@heroicons/react/24/solid/BackspaceIcon";
import S24_Bars2Icon from "@heroicons/react/24/solid/Bars2Icon";
import S24_BellIcon from "@heroicons/react/24/solid/BellIcon";
import S24_BoltIcon from "@heroicons/react/24/solid/BoltIcon";
import S24_BookmarkIcon from "@heroicons/react/24/solid/BookmarkIcon";
import S24_BuildingStorefrontIcon from "@heroicons/react/24/solid/BuildingStorefrontIcon";
import S24_CalendarDaysIcon from "@heroicons/react/24/solid/CalendarDaysIcon";
import S24_ChatBubbleBottomCenterTextIcon from "@heroicons/react/24/solid/ChatBubbleBottomCenterTextIcon";
import S24_ChatBubbleLeftEllipsisIcon from "@heroicons/react/24/solid/ChatBubbleLeftEllipsisIcon";
import S24_CheckCircleIcon from "@heroicons/react/24/solid/CheckCircleIcon";
import S24_CheckIcon from "@heroicons/react/24/solid/CheckIcon";
import S24_ChevronDownIcon from "@heroicons/react/24/solid/ChevronDownIcon";
import S24_ChevronLeftIcon from "@heroicons/react/24/solid/ChevronLeftIcon";
import S24_ChevronRightIcon from "@heroicons/react/24/solid/ChevronRightIcon";
import S24_ClockIcon from "@heroicons/react/24/solid/ClockIcon";
import S24_CloudIcon from "@heroicons/react/24/solid/CloudIcon";
import S24_Cog6ToothIcon from "@heroicons/react/24/solid/Cog6ToothIcon";
import S24_CommandLineIcon from "@heroicons/react/24/solid/CommandLineIcon";
import S24_ComputerDesktopIcon from "@heroicons/react/24/solid/ComputerDesktopIcon";
import S24_DocumentTextIcon from "@heroicons/react/24/solid/DocumentTextIcon";
import S24_EllipsisHorizontalIcon from "@heroicons/react/24/solid/EllipsisHorizontalIcon";
import S24_ExclamationCircleIcon from "@heroicons/react/24/solid/ExclamationCircleIcon";
import S24_ExclamationTriangleIcon from "@heroicons/react/24/solid/ExclamationTriangleIcon";
import S24_EyeSlashIcon from "@heroicons/react/24/solid/EyeSlashIcon";
import S24_FilmIcon from "@heroicons/react/24/solid/FilmIcon";
import S24_FireIcon from "@heroicons/react/24/solid/FireIcon";
import S24_FolderOpenIcon from "@heroicons/react/24/solid/FolderOpenIcon";
import S24_ForwardIcon from "@heroicons/react/24/solid/ForwardIcon";
import S24_GlobeAltIcon from "@heroicons/react/24/solid/GlobeAltIcon";
import S24_HomeIcon from "@heroicons/react/24/solid/HomeIcon";
import S24_InformationCircleIcon from "@heroicons/react/24/solid/InformationCircleIcon";
import S24_KeyIcon from "@heroicons/react/24/solid/KeyIcon";
import S24_LinkIcon from "@heroicons/react/24/solid/LinkIcon";
import S24_ListBulletIcon from "@heroicons/react/24/solid/ListBulletIcon";
import S24_LockClosedIcon from "@heroicons/react/24/solid/LockClosedIcon";
import S24_LockOpenIcon from "@heroicons/react/24/solid/LockOpenIcon";
import S24_MagnifyingGlassIcon from "@heroicons/react/24/solid/MagnifyingGlassIcon";
import S24_MinusIcon from "@heroicons/react/24/solid/MinusIcon";
import S24_MoonIcon from "@heroicons/react/24/solid/MoonIcon";
import S24_PaintBrushIcon from "@heroicons/react/24/solid/PaintBrushIcon";
import S24_PauseIcon from "@heroicons/react/24/solid/PauseIcon";
import S24_PencilIcon from "@heroicons/react/24/solid/PencilIcon";
import S24_PhotoIcon from "@heroicons/react/24/solid/PhotoIcon";
import S24_PlayCircleIcon from "@heroicons/react/24/solid/PlayCircleIcon";
import S24_PlayIcon from "@heroicons/react/24/solid/PlayIcon";
import S24_PlusIcon from "@heroicons/react/24/solid/PlusIcon";
import S24_PowerIcon from "@heroicons/react/24/solid/PowerIcon";
import S24_PuzzlePieceIcon from "@heroicons/react/24/solid/PuzzlePieceIcon";
import S24_QueueListIcon from "@heroicons/react/24/solid/QueueListIcon";
import S24_RectangleStackIcon from "@heroicons/react/24/solid/RectangleStackIcon";
import S24_SpeakerWaveIcon from "@heroicons/react/24/solid/SpeakerWaveIcon";
import S24_SpeakerXMarkIcon from "@heroicons/react/24/solid/SpeakerXMarkIcon";
import S24_Square2StackIcon from "@heroicons/react/24/solid/Square2StackIcon";
import S24_Squares2X2Icon from "@heroicons/react/24/solid/Squares2X2Icon";
import S24_StarIcon from "@heroicons/react/24/solid/StarIcon";
import S24_SunIcon from "@heroicons/react/24/solid/SunIcon";
import S24_TrashIcon from "@heroicons/react/24/solid/TrashIcon";
import S24_TvIcon from "@heroicons/react/24/solid/TvIcon";
import S24_UserCircleIcon from "@heroicons/react/24/solid/UserCircleIcon";
import S24_UserGroupIcon from "@heroicons/react/24/solid/UserGroupIcon";
import S24_UsersIcon from "@heroicons/react/24/solid/UsersIcon";
import S24_ViewColumnsIcon from "@heroicons/react/24/solid/ViewColumnsIcon";
import S24_XMarkIcon from "@heroicons/react/24/solid/XMarkIcon";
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

export const AlertCircle = /*#__PURE__*/ icon(S24_ExclamationCircleIcon, S20_ExclamationCircleIcon, S16_ExclamationCircleIcon);
export const ArrowDown = /*#__PURE__*/ icon(S24_ArrowDownIcon, S20_ArrowDownIcon, S16_ArrowDownIcon);
export const ArrowUp = /*#__PURE__*/ icon(S24_ArrowUpIcon, S20_ArrowUpIcon, S16_ArrowUpIcon);
export const ArrowUpRight = /*#__PURE__*/ icon(S24_ArrowUpRightIcon, S20_ArrowUpRightIcon, S16_ArrowUpRightIcon);
export const ArrowLeft = /*#__PURE__*/ icon(S24_ArrowLeftIcon, S20_ArrowLeftIcon, S16_ArrowLeftIcon);
export const Backspace = /*#__PURE__*/ icon(S24_BackspaceIcon, S20_BackspaceIcon, S16_BackspaceIcon);
export const Captions = /*#__PURE__*/ icon(S24_ChatBubbleBottomCenterTextIcon, S20_ChatBubbleBottomCenterTextIcon, S16_ChatBubbleBottomCenterTextIcon);
export const Check = /*#__PURE__*/ icon(S24_CheckIcon, S20_CheckIcon, S16_CheckIcon);
/** Select every item in a list (Continue Watching's selection). */
export const CheckAll = /*#__PURE__*/ icon(S24_CheckCircleIcon, S20_CheckCircleIcon, S16_CheckCircleIcon);
export const ChevronDown = /*#__PURE__*/ icon(S24_ChevronDownIcon, S20_ChevronDownIcon, S16_ChevronDownIcon);
export const ChevronLeft = /*#__PURE__*/ icon(S24_ChevronLeftIcon, S20_ChevronLeftIcon, S16_ChevronLeftIcon, "-3.5%");
export const ChevronRight = /*#__PURE__*/ icon(S24_ChevronRightIcon, S20_ChevronRightIcon, S16_ChevronRightIcon, "3.5%");
export const Close = /*#__PURE__*/ icon(S24_XMarkIcon, S20_XMarkIcon, S16_XMarkIcon);
export const Copy = /*#__PURE__*/ icon(S24_Square2StackIcon, S20_Square2StackIcon, S16_Square2StackIcon);
export const LinkIcon = /*#__PURE__*/ icon(S24_LinkIcon, S20_LinkIcon, S16_LinkIcon);
export const Share = /*#__PURE__*/ icon(S24_ArrowUpOnSquareIcon, S20_ArrowUpOnSquareIcon, S16_ArrowUpOnSquareIcon);
export const LogIcon = /*#__PURE__*/ icon(S24_DocumentTextIcon, S20_DocumentTextIcon, S16_DocumentTextIcon);
export const Controls = /*#__PURE__*/ icon(S24_CommandLineIcon, S20_CommandLineIcon, S16_CommandLineIcon);
export const Desktop = /*#__PURE__*/ icon(S24_ComputerDesktopIcon, S20_ComputerDesktopIcon, S16_ComputerDesktopIcon);
export const Bell = /*#__PURE__*/ icon(S24_BellIcon, S20_BellIcon, S16_BellIcon);
export const Edit = /*#__PURE__*/ icon(S24_PencilIcon, S20_PencilIcon, S16_PencilIcon);
export const Episodes = /*#__PURE__*/ icon(S24_RectangleStackIcon, S20_RectangleStackIcon, S16_RectangleStackIcon);
export const ExitFullscreen = /*#__PURE__*/ icon(S24_ArrowsPointingInIcon, S20_ArrowsPointingInIcon, S16_ArrowsPointingInIcon);
export const Fullscreen = /*#__PURE__*/ icon(S24_ArrowsPointingOutIcon, S20_ArrowsPointingOutIcon, S16_ArrowsPointingOutIcon);
export const Grid = /*#__PURE__*/ icon(S24_Squares2X2Icon, S20_Squares2X2Icon, S16_Squares2X2Icon);
/** A handle to drag a row by (the order of installed add-ons). */
export const Grip = /*#__PURE__*/ icon(S24_Bars2Icon, S20_Bars2Icon, S16_Bars2Icon);
export const Hidden = /*#__PURE__*/ icon(S24_EyeSlashIcon, S20_EyeSlashIcon, S16_EyeSlashIcon);
export const Info = /*#__PURE__*/ icon(S24_InformationCircleIcon, S20_InformationCircleIcon, S16_InformationCircleIcon);
export const Download = /*#__PURE__*/ icon(S24_ArrowDownTrayIcon, S20_ArrowDownTrayIcon, S16_ArrowDownTrayIcon);
/** A whole season or show at once (BatchDownload), set apart from one episode's Download. */
export const DownloadAll = /*#__PURE__*/ icon(S24_ArrowDownOnSquareStackIcon, S20_ArrowDownOnSquareStackIcon, S16_ArrowDownOnSquareStackIcon);
export const Instant = /*#__PURE__*/ icon(S24_BoltIcon, S20_BoltIcon, S16_BoltIcon);
export const Key = /*#__PURE__*/ icon(S24_KeyIcon, S20_KeyIcon, S16_KeyIcon);
export const LayoutList = /*#__PURE__*/ icon(S24_ListBulletIcon, S20_ListBulletIcon, S16_ListBulletIcon);
export const LayoutRow = /*#__PURE__*/ icon(S24_ViewColumnsIcon, S20_ViewColumnsIcon, S16_ViewColumnsIcon);
export const Lock = /*#__PURE__*/ icon(S24_LockClosedIcon, S20_LockClosedIcon, S16_LockClosedIcon);
export const Minus = /*#__PURE__*/ icon(S24_MinusIcon, S20_MinusIcon, S16_MinusIcon);
export const Moon = /*#__PURE__*/ icon(S24_MoonIcon, S20_MoonIcon, S16_MoonIcon);
// Shuffle: episodes in random order.
export const Shuffle = /*#__PURE__*/ icon(S24_ArrowsRightLeftIcon, S20_ArrowsRightLeftIcon, S16_ArrowsRightLeftIcon);
export const Feedback = /*#__PURE__*/ icon(S24_ChatBubbleLeftEllipsisIcon, S20_ChatBubbleLeftEllipsisIcon, S16_ChatBubbleLeftEllipsisIcon);
export const More = /*#__PURE__*/ icon(S24_EllipsisHorizontalIcon, S20_EllipsisHorizontalIcon, S16_EllipsisHorizontalIcon);
export const Warning = /*#__PURE__*/ icon(S24_ExclamationTriangleIcon, S20_ExclamationTriangleIcon, S16_ExclamationTriangleIcon);
export const Pause = /*#__PURE__*/ icon(S24_PauseIcon, S20_PauseIcon, S16_PauseIcon);
export const Picture = /*#__PURE__*/ icon(S24_PhotoIcon, S20_PhotoIcon, S16_PhotoIcon);
export const PlaylistIcon = LayoutList;
export const Play = /*#__PURE__*/ icon(S24_PlayIcon, S20_PlayIcon, S16_PlayIcon, "7%");
export const Plus = /*#__PURE__*/ icon(S24_PlusIcon, S20_PlusIcon, S16_PlusIcon);
export const Power = /*#__PURE__*/ icon(S24_PowerIcon, S20_PowerIcon, S16_PowerIcon);
export const Profile = /*#__PURE__*/ icon(S24_UserCircleIcon, S20_UserCircleIcon, S16_UserCircleIcon);
export const Puzzle = /*#__PURE__*/ icon(S24_PuzzlePieceIcon, S20_PuzzlePieceIcon, S16_PuzzlePieceIcon);
export const Reset = /*#__PURE__*/ icon(S24_ArrowUturnLeftIcon, S20_ArrowUturnLeftIcon, S16_ArrowUturnLeftIcon);
export const Search = /*#__PURE__*/ icon(S24_MagnifyingGlassIcon, S20_MagnifyingGlassIcon, S16_MagnifyingGlassIcon);
export const Services = /*#__PURE__*/ icon(S24_CloudIcon, S20_CloudIcon, S16_CloudIcon);
export const Settings = /*#__PURE__*/ icon(S24_Cog6ToothIcon, S20_Cog6ToothIcon, S16_Cog6ToothIcon);
export const SignOut = /*#__PURE__*/ icon(S24_ArrowRightStartOnRectangleIcon, S20_ArrowRightStartOnRectangleIcon, S16_ArrowRightStartOnRectangleIcon);
export const Store = /*#__PURE__*/ icon(S24_BuildingStorefrontIcon, S20_BuildingStorefrontIcon, S16_BuildingStorefrontIcon);
export const Star = /*#__PURE__*/ icon(S24_StarIcon, S20_StarIcon, S16_StarIcon);
export const OpenFile = /*#__PURE__*/ icon(S24_ArrowUpTrayIcon, S20_ArrowUpTrayIcon, S16_ArrowUpTrayIcon);
export const Folder = /*#__PURE__*/ icon(S24_FolderOpenIcon, S20_FolderOpenIcon, S16_FolderOpenIcon);
export const Bookmark = /*#__PURE__*/ icon(S24_BookmarkIcon, S20_BookmarkIcon, S16_BookmarkIcon);
export const Calendar = /*#__PURE__*/ icon(S24_CalendarDaysIcon, S20_CalendarDaysIcon, S16_CalendarDaysIcon);
export const SkipForward = /*#__PURE__*/ icon(S24_ForwardIcon, S20_ForwardIcon, S16_ForwardIcon);
export const Sources = /*#__PURE__*/ icon(S24_QueueListIcon, S20_QueueListIcon, S16_QueueListIcon);
export const Clock = /*#__PURE__*/ icon(S24_ClockIcon, S20_ClockIcon, S16_ClockIcon);
export const Speed = Clock;
export const Trash = /*#__PURE__*/ icon(S24_TrashIcon, S20_TrashIcon, S16_TrashIcon);
export const Trailer = /*#__PURE__*/ icon(S24_FilmIcon, S20_FilmIcon, S16_FilmIcon);
// Also AirPlay's: sending what plays to a TV (not Apple's own glyph).
export const Tv = /*#__PURE__*/ icon(S24_TvIcon, S20_TvIcon, S16_TvIcon);
export const Filters = /*#__PURE__*/ icon(S24_AdjustmentsHorizontalIcon, S20_AdjustmentsHorizontalIcon, S16_AdjustmentsHorizontalIcon);
export const Fire = /*#__PURE__*/ icon(S24_FireIcon, S20_FireIcon, S16_FireIcon);
export const Watched = CheckAll;
export const Users = /*#__PURE__*/ icon(S24_UsersIcon, S20_UsersIcon, S16_UsersIcon);
export const WatchParty = /*#__PURE__*/ icon(S24_UserGroupIcon, S20_UserGroupIcon, S16_UserGroupIcon);
export const Volume = /*#__PURE__*/ icon(S24_SpeakerWaveIcon, S20_SpeakerWaveIcon, S16_SpeakerWaveIcon);
export const PlayCircle = /*#__PURE__*/ icon(S24_PlayCircleIcon, S20_PlayCircleIcon, S16_PlayCircleIcon);
export const DownloadCircle = /*#__PURE__*/ icon(S24_ArrowDownCircleIcon, S20_ArrowDownCircleIcon, S16_ArrowDownCircleIcon);
export const Adjustments = Filters;
export const Globe = /*#__PURE__*/ icon(S24_GlobeAltIcon, S20_GlobeAltIcon, S16_GlobeAltIcon);
export const PaintBrush = /*#__PURE__*/ icon(S24_PaintBrushIcon, S20_PaintBrushIcon, S16_PaintBrushIcon);
export const Home = /*#__PURE__*/ icon(S24_HomeIcon, S20_HomeIcon, S16_HomeIcon);
export const VolumeMuted = /*#__PURE__*/ icon(S24_SpeakerXMarkIcon, S20_SpeakerXMarkIcon, S16_SpeakerXMarkIcon);
// The screen's brightness (the player's swipe on the left half).
export const Brightness = /*#__PURE__*/ icon(S24_SunIcon, S20_SunIcon, S16_SunIcon);
export const Unlock = /*#__PURE__*/ icon(S24_LockOpenIcon, S20_LockOpenIcon, S16_LockOpenIcon);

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
export const Pin = /*#__PURE__*/ drawn(
  /*#__PURE__*/ tilted(24, PIN_24, 1.5),
  /*#__PURE__*/ tilted(20, PIN_20, 1.25),
  /*#__PURE__*/ tilted(16, PIN_16, 1),
);
/** The player's Pin window once the window is pinned: the pushpin upright, pushed in. */
export const Pinned = /*#__PURE__*/ drawn({ grid: 24, shape: PIN_24 }, { grid: 20, shape: PIN_20 }, { grid: 16, shape: PIN_16 });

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
export const Cast = /*#__PURE__*/ lined(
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
export const CropFit = /*#__PURE__*/ lined(
  <>
    {SCREEN}
    <rect x={5} y={9.5} width={14} height={5} rx={0.5} fill="currentColor" strokeWidth={0} />
  </>,
);
/** Crop black bars: the picture's own bars cut away, so it fills the screen. */
export const CropBars = /*#__PURE__*/ lined(
  <>
    {SCREEN}
    <rect x={5} y={7.5} width={14} height={9} rx={0.75} fill="currentColor" strokeWidth={0} />
  </>,
);
/** Fill window: the picture covers the screen, edge to edge. */
export const CropFill = /*#__PURE__*/ lined(<rect x={2} y={4.5} width={20} height={15} rx={2.25} fill="currentColor" />);
