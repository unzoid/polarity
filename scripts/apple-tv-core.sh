#!/usr/bin/env bash
# Builds crates/ffi for Apple TV into apple-tv/Core: scripts/apple-tv-core.sh [out dir]
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
out=${1:-$root/apple-tv/Core}
mkdir -p "$out"
out=$(cd "$out" && pwd)
export TVOS_DEPLOYMENT_TARGET=17.0
bash "$root/scripts/apple-core.sh" "$out" "$out" aarch64-apple-tvos aarch64-apple-tvos-sim
echo "Wrote $out/PolarCoreFFI.xcframework and $out/PolarCore.swift." >&2
