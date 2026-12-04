#!/usr/bin/env bash
# Builds crates/ffi for Apple TV into apple/PolarKit: scripts/apple-tv-core.sh [sim|device|all|out_dir]
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
arg=${1:-all}
core_out="$root/apple/PolarKit/Core"
swift_out="$root/apple/PolarKit/Sources/PolarFFI"
case "$arg" in
	sim) targets="aarch64-apple-tvos-sim" ;;
	device) targets="aarch64-apple-tvos" ;;
	all) targets="aarch64-apple-tvos aarch64-apple-tvos-sim" ;;
	*)
		mkdir -p "$arg"
		core_out=$(cd "$arg" && pwd)
		swift_out="$core_out"
		targets="aarch64-apple-tvos aarch64-apple-tvos-sim"
		;;
esac

export TVOS_DEPLOYMENT_TARGET=17.0
# shellcheck disable=SC2086
bash "$root/scripts/apple-core.sh" "$core_out" "$swift_out" $targets
echo "Wrote $core_out/PolarCoreFFI.xcframework and $swift_out/PolarCore.swift ($arg)." >&2
