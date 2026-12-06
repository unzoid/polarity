#!/bin/sh
# Android emulator smoke test (e2e-app.yml): install debug APK, verify launch, libmpv load, and Back without crash.
# Usage: e2e/android/smoke.sh <apk>
set -u
apk="$1"
pkg=app.getpolar.desktop
out="$(dirname "$0")/out"
mkdir -p "$out"

run() {
  echo "+ $*" >&2
  "$@"
  status=$?
  [ "$status" -eq 0 ] || echo "  (exit status $status)" >&2
  return "$status"
}

fail() {
  echo "$*" >&2
  run adb get-state > "$out/adb-state.txt" 2>&1
  exit 1
}

shot() { run adb exec-out screencap -p > "$out/$1.png"; }
crashed() { adb logcat -d -b crash | grep -q "$pkg"; }
pid() { adb shell pidof "$pkg" | tr -d '\r'; }
read_polar_log() {
  adb shell "run-as $pkg sh -c 'f=\$(find . -name polar.log | head -n 1); [ -n \"\$f\" ] && cat \"\$f\"'" 2>/dev/null
}

run adb wait-for-device || fail "No emulator or device on adb."
run adb install -r "$apk" || fail "Installing the APK failed."
run adb logcat -c
run adb shell am start -W -n "$pkg/.MainActivity" || fail "Starting the app failed."
waited=0
ready=0
while [ "$waited" -lt 30 ]; do
  crashed && break
  running="$(pid)"
  if [ -n "$running" ]; then
    read_polar_log > "$out/polar.log"
    if grep -qE 'libmpv loaded|no libmpv' "$out/polar.log"; then
      ready=1
      break
    fi
  fi
  sleep 1
  waited=$((waited + 1))
done
[ "$ready" -eq 1 ] && sleep 2

shot started
run adb logcat -d > "$out/logcat-started.txt"
crashed && fail "The app crashed after starting (logcat in $out)."
running="$(pid)"
[ -n "$running" ] || fail "The app stopped after starting: no process (logcat in $out)."
echo "Running as process $running."

if command -v unzip > /dev/null; then list() { unzip -l "$apk"; }; else list() { python3 -m zipfile -l "$apk"; }; fi
list > "$out/apk-files.txt" 2>&1 || fail "Couldn't list the APK's files ($out/apk-files.txt)."

if grep -q 'lib/x86_64/libmpv.so' "$out/apk-files.txt"; then
  run adb shell "run-as $pkg sh -c 'cat \"\$(find . -name polar.log | head -n 1)\"'" > "$out/polar.log" 2>&1
  run adb shell run-as "$pkg" cat "/proc/$running/maps" > "$out/maps.txt" 2>&1
  grep -q '^[0-9a-f]' "$out/maps.txt" && maps=read || maps=unreadable
  if grep -q 'libmpv loaded' "$out/polar.log"; then
    echo "libmpv loaded (the app's log says so)."
  elif [ "$maps" = read ] && grep -q 'libmpv\.so' "$out/maps.txt"; then
    echo "libmpv loaded (it is in the app's memory map)."
  elif grep -q 'no libmpv' "$out/polar.log"; then
    echo "The APK carries libmpv but the app couldn't load it; its log says:" >&2
    grep 'no libmpv' "$out/polar.log" >&2
    fail "(log and memory map in $out)"
  elif [ "$maps" = read ]; then
    fail "The APK carries libmpv but the app didn't load it: not in its memory map, nothing in its log ($out)."
  else
    echo "Couldn't check whether the app loaded libmpv: neither its log nor its memory map could be read ($out):" >&2
    head -n 3 "$out/maps.txt" "$out/polar.log" >&2
    fail "(see above)"
  fi
else
  echo "The APK carries no libmpv: the player uses the web view's video."
fi

run adb shell input keyevent 4 || fail "Sending Back failed."
sleep 5
shot after-back
run adb logcat -d > "$out/logcat-after-back.txt"
crashed && fail "The app crashed on Back (logcat in $out)."
run adb shell am force-stop "$pkg"
echo "Started (ready in ${waited}s), took Back without a crash."
