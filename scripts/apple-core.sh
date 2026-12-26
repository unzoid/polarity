#!/usr/bin/env bash
# Shared Apple UniFFI + xcframework build helper for ios-core.sh and apple-tv-core.sh (bash 3.2 safe).
#   scripts/apple-core.sh <core_out> <swift_out> <targets...>
# Set POLAR_RUST_PROFILE (default: release; e.g. apple-sim for CI simulator builds) to select the Cargo profile.
set -euo pipefail

if [ "$#" -lt 3 ]; then
	echo "usage: scripts/apple-core.sh <core_out> <swift_out> <targets...>" >&2
	exit 1
fi

core_out=$1; swift_out=$2; shift 2
targets="$*"
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
mkdir -p "$core_out" "$swift_out"
core_out=$(cd "$core_out" && pwd)
swift_out=$(cd "$swift_out" && pwd)
cd "$root"
target_dir=${CARGO_TARGET_DIR:-$root/target}

profile=${POLAR_RUST_PROFILE:-release}
case "$profile" in
dev|test) profile_dir=debug ;;
release|bench) profile_dir=release ;;
*) profile_dir=$profile ;;
esac

sync_if_changed() {
	local src=$1 dst=$2
	if [ -L "$dst" ] || [ ! -f "$dst" ] || ! cmp -s "$src" "$dst"; then
		rm -rf "$dst"
		mkdir -p "$(dirname "$dst")"
		cp "$src" "$dst"
	fi
}

sync_tree() {
	local src_dir=$1 dst_dir=$2 rel
	if [ ! -d "$dst_dir" ] || [ -L "$dst_dir" ]; then
		rm -rf "$dst_dir"
		cp -R "$src_dir" "$dst_dir"
		return
	fi
	while IFS= read -r rel; do
		[ -n "$rel" ] || continue
		if [ ! -f "$src_dir/$rel" ]; then
			rm -f "$dst_dir/$rel"
		fi
	done < <(cd "$dst_dir" && find . \( -type f -o -type l \) | sed 's|^\./||')
	while IFS= read -r rel; do
		[ -n "$rel" ] || continue
		if [ ! -d "$src_dir/$rel" ]; then
			rm -rf "$dst_dir/$rel"
		fi
	done < <(cd "$dst_dir" && find . -mindepth 1 -type d | sed 's|^\./||')
	while IFS= read -r rel; do
		[ -n "$rel" ] || continue
		sync_if_changed "$src_dir/$rel" "$dst_dir/$rel"
	done < <(cd "$src_dir" && find . -type f | sed 's|^\./||')
}

gen=$(mktemp -d)
trap 'rm -rf "$gen"' EXIT

if [ -n "${POLAR_UNIFFI_BINDGEN:-}" ] && [ -x "$POLAR_UNIFFI_BINDGEN" ]; then
	uniffi_bindgen=$POLAR_UNIFFI_BINDGEN
else
	cargo build --manifest-path "$root/crates/uniffi-bindgen/Cargo.toml" --target-dir "$target_dir" --locked
	uniffi_bindgen=$target_dir/debug/uniffi-bindgen
fi

if [ "$(uname -s)" != Darwin ]; then
	cargo rustc -p polar-ffi --lib --locked --crate-type=cdylib
	"$uniffi_bindgen" generate \
		--library "$target_dir/debug/libpolar_ffi.so" \
		--language swift \
		--out-dir "$gen"
	sync_if_changed "$gen/PolarCore.swift" "$swift_out/PolarCore.swift"
	echo "Wrote $swift_out/PolarCore.swift. Building PolarCoreFFI.xcframework requires macOS with Xcode." >&2
	exit 0
fi

installed_targets=$(rustup target list --installed | tr -d '\r')
missing_targets=""
# shellcheck disable=SC2086
for t in $targets; do
	if ! printf '%s\n' "$installed_targets" | grep -Fxq -- "$t"; then
		missing_targets="$missing_targets $t"
	fi
done
if [ -n "$missing_targets" ]; then
	# shellcheck disable=SC2086
	rustup target add $missing_targets
fi

first_target=""
# shellcheck disable=SC2086
for t in $targets; do
	cargo rustc -p polar-ffi --lib --profile "$profile" --locked --target "$t" --crate-type=staticlib
	if [ -z "$first_target" ]; then
		first_target=$t
	fi
done

if [ -z "$first_target" ]; then
	echo "usage: scripts/apple-core.sh <core_out> <swift_out> <targets...>" >&2
	exit 1
fi

"$uniffi_bindgen" generate \
	--library "$target_dir/$first_target/$profile_dir/libpolar_ffi.a" \
	--language swift \
	--out-dir "$gen"
sync_if_changed "$gen/PolarCore.swift" "$swift_out/PolarCore.swift"

mkdir -p "$gen/headers"
cp "$gen/PolarCoreFFI.h" "$gen/headers/"
cp "$gen/PolarCoreFFI.modulemap" "$gen/headers/module.modulemap"

args=()
# shellcheck disable=SC2086
for t in $targets; do
	args+=(-library "$target_dir/$t/$profile_dir/libpolar_ffi.a" -headers "$gen/headers")
done

xcodebuild -create-xcframework "${args[@]}" -output "$gen/PolarCoreFFI.xcframework"
sync_tree "$gen/PolarCoreFFI.xcframework" "$core_out/PolarCoreFFI.xcframework"
