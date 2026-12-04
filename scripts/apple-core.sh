#!/usr/bin/env bash
# Shared Apple UniFFI + xcframework build helper for ios-core.sh and apple-tv-core.sh (bash 3.2 safe).
#   scripts/apple-core.sh <core_out> <swift_out> <targets...>
set -euo pipefail

core_out=$1; swift_out=$2; shift 2
targets="$*"
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
mkdir -p "$core_out" "$swift_out"
cd "$root"
target_dir=${CARGO_TARGET_DIR:-$root/target}

# Generate Swift bindings from a host build (target-independent).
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
rustup target add $targets
args=()
mkdir -p "$gen/headers"
cp "$gen/PolarCoreFFI.h" "$gen/headers/"
cp "$gen/PolarCoreFFI.modulemap" "$gen/headers/module.modulemap"
for t in $targets; do
	cargo build -p polar-ffi --lib --release --locked --target "$t"
	args+=(-library "$target_dir/$t/release/libpolar_ffi.a" -headers "$gen/headers")
done

rm -rf "$core_out/PolarCoreFFI.xcframework"
xcodebuild -create-xcframework "${args[@]}" -output "$core_out/PolarCoreFFI.xcframework"
