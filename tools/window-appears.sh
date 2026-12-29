#!/usr/bin/env bash
# Starts a program on a screen that nobody sees and waits until its window is there. Then it is
# asked to end.
#
#   tools/window-appears.sh <program>
#
# Needs xvfb and xdotool. Fails if there is no window within half a minute, or if the program
# has ended by then. The program gets folders of its own and neither the desktop nor the message
# bus of the user: with WAYLAND_DISPLAY or XDG_RUNTIME_DIR it would come up on the real screen.
set -euo pipefail

if [ "${2:-}" != "on its own screen" ]; then
  folder="$(mktemp -d)"
  trap 'rm -rf -- "$folder"' EXIT
  mkdir -m 700 "$folder/run"
  env --ignore-environment PATH="$PATH" HOME="$folder" XDG_RUNTIME_DIR="$folder/run" LANG=C.UTF-8 \
    DBUS_SESSION_BUS_ADDRESS="unix:path=$folder/run/none" \
    xvfb-run -a "$0" "$(realpath -- "$1")" "on its own screen"
  exit
fi

"$1" &
program=$!
for _ in $(seq 60); do
  sleep 0.5
  kill -0 "$program" || { echo "Error: the program has ended." >&2; exit 1; }
  if xdotool search --onlyvisible --name KeeMesh > /dev/null 2>&1; then
    sleep 2
    kill "$program" || { echo "Error: the program has ended." >&2; exit 1; }
    wait "$program" || true
    echo "The window is there."
    exit 0
  fi
done
echo "Error: there is no window after half a minute." >&2
kill "$program"
exit 1
