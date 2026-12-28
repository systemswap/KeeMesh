#!/usr/bin/env bash
# Builds KeeMesh for release and puts the result into published/ next to this script.
#
#   ./publish.sh linux      the program for Linux (x86_64) in published/linux-x64/
#
# Next to the program lie its icon, the licence texts and the two scripts that add it to the
# application menu and remove it again (einrichten.sh, entfernen.sh). Each run replaces what
# an earlier run has put there. Nothing is installed, and no tool involved sends usage data.
set -euo pipefail

HERE="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")" && pwd)"
PROGRAM="KeeMesh"

if [ "${1:-}" != linux ] || [ $# -ne 1 ]; then
  sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
fi
OUT="$HERE/published/linux-x64"

# A program that is running is not replaced.
if pgrep -f -- "$OUT/$PROGRAM" > /dev/null 2>&1; then
  echo "KeeMesh from $OUT is running. Close it and start the script again." >&2
  exit 1
fi

export DO_NOT_TRACK=1
# Only the tests need the names of the elements in the program.
unset SLINT_EMIT_DEBUG_INFO
cd "$HERE"

# The program must not carry paths of the machine it was built on. The flags are passed in
# the encoded form because such a path may contain spaces. A target folder of its own keeps
# these flags from forcing a rebuild of everything else.
separator=$'\x1f'
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HERE=.$separator--remap-path-prefix=$HOME=~"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HERE/target}/publish"
cargo build --release --locked --package keemesh-app
built="$CARGO_TARGET_DIR/release/keemesh"

if grep -a -q -F -e "$HOME" -e "$HERE" "$built"; then
  echo "Error: the program contains a path of this machine. Nothing was published." >&2
  exit 1
fi

mkdir -p "$OUT"
rm -rf -- "$OUT/$PROGRAM" "$OUT/einrichten.sh" "$OUT/entfernen.sh" "$OUT/keemesh.svg" \
  "$OUT/LICENSE" "$OUT/THIRD-PARTY-NOTICES.md" "$OUT/licenses"
install -m 755 "$built" "$OUT/$PROGRAM"
install -m 755 platform/linux/einrichten.sh platform/linux/entfernen.sh "$OUT/"
install -m 644 assets/icon/keemesh.svg LICENSE "$OUT/"
if [ -f THIRD-PARTY-NOTICES.md ]; then install -m 644 THIRD-PARTY-NOTICES.md "$OUT/"; fi
if [ -d licenses ]; then cp -r licenses "$OUT/licenses"; fi

# An existing menu entry is brought up to date; a new one is only made by the user. The
# default program for the files stays the one the user has chosen.
if [ -f "${XDG_DATA_HOME:-$HOME/.local/share}/applications/$PROGRAM.desktop" ]; then
  "$OUT/einrichten.sh" --menu-only
fi

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
echo "Published: KeeMesh $version in $OUT"
