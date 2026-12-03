#!/usr/bin/env bash
# Embeds the 9 LGPL dynamic libmpv/FFmpeg frameworks and their licence texts into Polarity.app
# during an Xcode build (apple/project.yml).
#
# When apple/Vendor/mpv (or src-tauri/vendor/ios) is absent—for example in a fast CI smoke build
# that only verifies SwiftUI + UniFFI—this script logs a note and succeeds so the app can run in
# AVPlayer fallback mode. Set POLAR_REQUIRE_MPV=1 to require all 9 LGPL frameworks and licences.
#
# Written for the bash 3.2 macOS ships, too.
set -euo pipefail

FRAMEWORKS="Libavcodec Libavfilter Libavformat Libavutil Libfribidi Libmpv Libplacebo Libswresample Libswscale"
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
require_mpv=${POLAR_REQUIRE_MPV:-0}

vendor=""
if [ -d "$root/apple/Vendor/mpv/frameworks" ]; then
	vendor="$root/apple/Vendor/mpv"
elif [ -d "$root/src-tauri/vendor/ios/frameworks" ]; then
	vendor="$root/src-tauri/vendor/ios"
fi

if [ -z "$vendor" ]; then
	if [ "$require_mpv" = "1" ]; then
		echo "error: POLAR_REQUIRE_MPV=1 but no iOS libmpv frameworks were found in apple/Vendor/mpv or src-tauri/vendor/ios." >&2
		exit 1
	fi
	echo "note: iOS libmpv frameworks not present; skipping embed (clean fallback mode)."
	exit 0
fi

case "${PLATFORM_NAME:-iphonesimulator}" in
	iphonesimulator) slice="ios-arm64-simulator" ;;
	iphoneos) slice="ios-arm64" ;;
	*)
		echo "note: unsupported PLATFORM_NAME=${PLATFORM_NAME:-}; skipping iOS libmpv embed."
		exit 0
		;;
esac

# Verify every expected LGPL framework has the requested slice before copying anything.
for name in $FRAMEWORKS; do
	src_fw="$vendor/frameworks/$name.xcframework/$slice/$name.framework"
	if [ ! -d "$src_fw" ]; then
		if [ "$require_mpv" = "1" ]; then
			echo "error: missing $name.framework slice $slice in $vendor/frameworks." >&2
			exit 1
		fi
		echo "note: $name.framework does not have slice $slice in $vendor/frameworks; skipping embed."
		exit 0
	fi
done

fw_dest="${TARGET_BUILD_DIR:?TARGET_BUILD_DIR not set}/${FRAMEWORKS_FOLDER_PATH:?FRAMEWORKS_FOLDER_PATH not set}"
res_dest="${TARGET_BUILD_DIR}/${UNLOCALIZED_RESOURCES_FOLDER_PATH:?UNLOCALIZED_RESOURCES_FOLDER_PATH not set}/licenses/mpv"
mkdir -p "$fw_dest" "$res_dest"

for name in $FRAMEWORKS; do
	src_fw="$vendor/frameworks/$name.xcframework/$slice/$name.framework"
	dst_fw="$fw_dest/$name.framework"
	rm -rf "$dst_fw"
	cp -R "$src_fw" "$dst_fw"
	if [ "${CODE_SIGNING_ALLOWED:-NO}" = "YES" ] && [ -n "${EXPANDED_CODE_SIGN_IDENTITY:-}" ] && [ "${EXPANDED_CODE_SIGN_IDENTITY}" != "-" ]; then
		/usr/bin/codesign --force --sign "$EXPANDED_CODE_SIGN_IDENTITY" --preserve-metadata=identifier,entitlements --timestamp=none "$dst_fw"
	elif [ "${PLATFORM_NAME:-}" = "iphonesimulator" ]; then
		/usr/bin/codesign --force --sign - --timestamp=none "$dst_fw"
	fi
done

if [ -d "$vendor/licenses" ]; then
	rm -rf "$res_dest"
	mkdir -p "$res_dest"
	cp -R "$vendor/licenses/"* "$res_dest/"
elif [ "$require_mpv" = "1" ]; then
	echo "error: POLAR_REQUIRE_MPV=1 but $vendor/licenses is missing." >&2
	exit 1
fi

echo "Embedded 9 LGPL libmpv frameworks ($slice) and licences from $vendor."
