#!/usr/bin/env bash
# Builds crates/ffi for iOS/iPadOS into apple/PolarKit: scripts/ios-core.sh [sim|device|all]
set -euo pipefail

mode=${1:-all}
case "$mode" in
	sim) targets="aarch64-apple-ios-sim" ;;
	device) targets="aarch64-apple-ios" ;;
	all) targets="aarch64-apple-ios aarch64-apple-ios-sim" ;;
	*) echo "usage: scripts/ios-core.sh [sim|device|all]" >&2; exit 1 ;;
esac

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
export IPHONEOS_DEPLOYMENT_TARGET=17.0
# shellcheck disable=SC2086
bash "$root/scripts/apple-core.sh" "$root/apple/PolarKit/Core" "$root/apple/PolarKit/Sources/PolarFFI" $targets

if [ "$(uname -s)" = Darwin ] && [ ! -d "$root/apple/Vendor/mpv/frameworks" ] && [ -d "$root/src-tauri/vendor/ios/frameworks" ]; then
	mkdir -p "$root/apple/Vendor/mpv"
	cp -R "$root/src-tauri/vendor/ios/frameworks" "$root/apple/Vendor/mpv/"
	[ -d "$root/src-tauri/vendor/ios/licenses" ] && cp -R "$root/src-tauri/vendor/ios/licenses" "$root/apple/Vendor/mpv/"
fi
echo "Wrote $root/apple/PolarKit/Core/PolarCoreFFI.xcframework and PolarCore.swift ($mode)." >&2
