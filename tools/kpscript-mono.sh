#!/usr/bin/env bash
# Runs KPScript, the scripting tool of KeePass, under mono for the tests that
# compare KeeMesh with the original (TEST-03, TEST-04).
#
# Usage: KEEPASS_FOLDER=<folder> kpscript-mono.sh <arguments of KPScript>
#
# KEEPASS_FOLDER is a folder with KeePass.exe and KPScript.exe of the same
# version. Both are only run as a test tool and are not part of KeeMesh. The
# tests find this script through the variable KEEMESH_KPSCRIPT. It needs mono,
# xvfb-run and timeout.
#
# Every call has a home folder of its own, so that the settings of the user
# are neither read nor written and several calls can run at the same time. The
# only screen is a virtual one: no window appears on the desktop, and a call
# that waits for an answer in a window ends after two minutes.
set -uo pipefail

folder=${KEEPASS_FOLDER:?the folder with KeePass.exe and KPScript.exe}
if [ ! -f "$folder/KPScript.exe" ] || [ ! -f "$folder/KeePass.exe" ]; then
	echo "E: KEEPASS_FOLDER has no KPScript.exe or no KeePass.exe" >&2
	exit 2
fi
home=$(mktemp -d "${TMPDIR:-/tmp}/kpscript-XXXXXXXX") || exit 2
trap 'rm -rf -- "$home"' EXIT

# Two calls that look for a free number of a screen at the same moment find the
# same one. Each starts to look at a number of its own.
screen=$((100 + $$ % 20000))

# The virtual screen still writes its cache while the folder is removed.
export MESA_SHADER_CACHE_DISABLE=true

env -u DISPLAY -u WAYLAND_DISPLAY HOME="$home" LC_ALL=C.UTF-8 TMPDIR="$home" \
	XDG_CONFIG_HOME="$home/config" XDG_DATA_HOME="$home/data" XDG_CACHE_HOME="$home/cache" \
	xvfb-run -a -n "$screen" timeout 120 mono "$folder/KPScript.exe" "$@"
