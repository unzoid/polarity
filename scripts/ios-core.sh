#!/usr/bin/env bash
# Builds the shared Rust core (crates/ffi + crates/app) for the native iOS/iPadOS app
# and generates its Swift bindings with UniFFI.
# Runs on macOS with Xcode and rustup; elsewhere it writes only PolarCore.swift.
#
#   scripts/ios-core.sh [sim|device|all]   default: all
#
# Writes into apple/PolarKit:
#   Core/PolarCoreFFI.xcframework          static library for iOS / Simulator + C header & module map
#   Sources/PolarFFI/PolarCore.swift       Swift bindings (`Core`, `coreInfo()`, `playerOptions()`, ...)
#
# Written for the bash 3.2 macOS ships, too.
set -euo pipefail

mode=${1:-all}
case "$mode" in
	sim) TARGETS="aarch64-apple-ios-sim" ;;
	device) TARGETS="aarch64-apple-ios" ;;
	all) TARGETS="aarch64-apple-ios aarch64-apple-ios-sim" ;;
	*)
		echo "usage: scripts/ios-core.sh [sim|device|all]" >&2
		exit 1
		;;
esac

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
kit="$root/apple/PolarKit"
core_out="$kit/Core"
swift_out="$kit/Sources/PolarFFI"
mkdir -p "$core_out" "$swift_out"
cd "$root"
target_dir=${CARGO_TARGET_DIR:-$root/target}

# Minimum iOS version (matches apple/project.yml and scripts/ios-mpv.sh).
export IPHONEOS_DEPLOYMENT_TARGET=17.0

# Generate the Swift bindings from a host build: the UniFFI interface is target-independent.
cargo build -p polar-ffi --features bindgen --bin uniffi-bindgen --locked
cargo build -p polar-ffi --lib --locked
case "$(uname -s)" in
Darwin) host_lib="$target_dir/debug/libpolar_ffi.dylib" ;;
*) host_lib="$target_dir/debug/libpolar_ffi.so" ;;
esac

gen=$(mktemp -d)
trap 'rm -rf "$gen"' EXIT
"$target_dir/debug/uniffi-bindgen" generate --library "$host_lib" --language swift --out-dir "$gen"
cp "$gen/PolarCore.swift" "$swift_out/PolarCore.swift"

if [ "$(uname -s)" != Darwin ]; then
	echo "Wrote $swift_out/PolarCore.swift. Building PolarCoreFFI.xcframework requires macOS with Xcode." >&2
	exit 0
fi

# shellcheck disable=SC2086
rustup target add $TARGETS
args=()
mkdir -p "$gen/headers"
cp "$gen/PolarCoreFFI.h" "$gen/headers/"
cp "$gen/PolarCoreFFI.modulemap" "$gen/headers/module.modulemap"
for t in $TARGETS; do
	cargo build -p polar-ffi --lib --release --locked --target "$t"
	args+=(-library "$target_dir/$t/release/libpolar_ffi.a" -headers "$gen/headers")
done

rm -rf "$core_out/PolarCoreFFI.xcframework"
xcodebuild -create-xcframework "${args[@]}" -output "$core_out/PolarCoreFFI.xcframework"

# If LGPL iOS libmpv frameworks were already built into src-tauri/vendor/ios, mirror them into apple/Vendor/mpv.
if [ ! -d "$root/apple/Vendor/mpv/frameworks" ] && [ -d "$root/src-tauri/vendor/ios/frameworks" ]; then
	mkdir -p "$root/apple/Vendor/mpv"
	cp -R "$root/src-tauri/vendor/ios/frameworks" "$root/apple/Vendor/mpv/"
	if [ -d "$root/src-tauri/vendor/ios/licenses" ]; then
		cp -R "$root/src-tauri/vendor/ios/licenses" "$root/apple/Vendor/mpv/"
	fi
fi

echo "Wrote $core_out/PolarCoreFFI.xcframework and $swift_out/PolarCore.swift ($mode)." >&2
