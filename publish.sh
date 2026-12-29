#!/usr/bin/env bash
# Builds KeeMesh for release and puts the result into published/ next to this script.
#
#   ./publish.sh linux      the program for Linux (x86_64) in published/linux-x64/
#   ./publish.sh windows    the program for Windows 10 and 11 (x86_64) in published/windows-x64/
#
# Next to the program lie the licence texts, and for Linux its icon and the two scripts that add
# it to the application menu and remove it again (einrichten.sh, entfernen.sh). Each run replaces
# what an earlier run has put there. Nothing is installed, and no tool involved sends usage data.
# Both are built under Linux; the one for Windows needs the compiler of mingw-w64.
set -euo pipefail

HERE="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")" && pwd)"
PROGRAM="KeeMesh"

SYSTEM="${1:-}"
if { [ "$SYSTEM" != linux ] && [ "$SYSTEM" != windows ]; } || [ $# -ne 1 ]; then
  sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//' >&2
  exit 2
fi
OUT="$HERE/published/$SYSTEM-x64"

# A program that is running is not replaced.
if pgrep -f -- "$OUT/$PROGRAM" > /dev/null 2>&1; then
  echo "KeeMesh from $OUT is running. Close it and start the script again." >&2
  exit 1
fi

if [ "$SYSTEM" = windows ]; then
  TARGET=x86_64-pc-windows-gnu
  MINGW=x86_64-w64-mingw32
  for tool in gcc windres objdump; do
    command -v "$MINGW-$tool" > /dev/null || {
      echo "$MINGW-$tool is missing. It comes with:" >&2
      echo "  Debian: sudo apt install gcc-mingw-w64-x86-64" >&2
      echo "  Fedora: sudo dnf install mingw64-gcc mingw64-binutils" >&2
      exit 1
    }
  done
fi

export DO_NOT_TRACK=1
# Only the tests need the names of the elements in the program.
unset SLINT_EMIT_DEBUG_INFO
cd "$HERE"

# The program must not carry paths of the machine it was built on. The flags are passed in
# the encoded form because such a path may contain spaces. A target folder of its own keeps
# these flags from forcing a rebuild of everything else.
separator=$'\x1f'
CARGO_TARGET_DIR="$(realpath -sm -- "${CARGO_TARGET_DIR:-$HERE/target}")/publish"
export CARGO_TARGET_DIR
# The last one that fits counts, and the folder for the build can be anywhere.
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HERE=.$separator--remap-path-prefix=$HOME=~"
CARGO_ENCODED_RUSTFLAGS+="$separator--remap-path-prefix=$CARGO_TARGET_DIR=target"
export CARGO_ENCODED_RUSTFLAGS
if [ "$SYSTEM" = windows ]; then
  # The parts of C are compiled with a compiler of their own and name their files as well. What
  # they need of its libraries becomes part of the program.
  CARGO_ENCODED_RUSTFLAGS+="$separator-Ctarget-feature=+crt-static"
  export CFLAGS_x86_64_pc_windows_gnu="-ffile-prefix-map=$HOME=~"
  cargo build --release --locked --package keemesh-app --target "$TARGET"
  built="$CARGO_TARGET_DIR/$TARGET/release/keemesh.exe"
else
  cargo build --release --locked --package keemesh-app
  built="$CARGO_TARGET_DIR/release/keemesh"
fi

if grep -a -q -F -e "$HOME" -e "$HERE" -e "${CARGO_TARGET_DIR#"$HOME"}" "$built"; then
  echo "Error: the program contains a path of this machine. Nothing was published." >&2
  exit 1
fi

if [ "$SYSTEM" = windows ]; then
  # The program is a single file: everything else that it loads belongs to Windows.
  if "$MINGW-objdump" -p "$built" | grep -i -E 'DLL Name: (lib|vcruntime|msvcp)'; then
    echo "Error: the program needs these files. Nothing was published." >&2
    exit 1
  fi
  # Without the tool for it, cargo builds the program all the same and only warns.
  if ! grep -a -q longPathAware "$built"; then
    echo "Error: the program has no icon, no version and no manifest. Nothing was published." >&2
    exit 1
  fi
fi

mkdir -p "$OUT"
rm -rf -- "$OUT/$PROGRAM" "$OUT/$PROGRAM.exe" "$OUT/einrichten.sh" "$OUT/entfernen.sh" "$OUT/keemesh.svg" \
  "$OUT/LICENSE" "$OUT/THIRD-PARTY-NOTICES.md" "$OUT/licenses"
if [ "$SYSTEM" = windows ]; then
  install -m 755 "$built" "$OUT/$PROGRAM.exe"
else
  install -m 755 "$built" "$OUT/$PROGRAM"
  install -m 755 platform/linux/einrichten.sh platform/linux/entfernen.sh "$OUT/"
  install -m 644 assets/icon/keemesh.svg "$OUT/"
fi
install -m 644 LICENSE "$OUT/"
if [ -f THIRD-PARTY-NOTICES.md ]; then install -m 644 THIRD-PARTY-NOTICES.md "$OUT/"; fi
if [ -d licenses ]; then cp -r licenses "$OUT/licenses"; fi

# An existing menu entry is brought up to date; a new one is only made by the user. The
# default program for the files stays the one the user has chosen.
if [ "$SYSTEM" = linux ] && [ -f "${XDG_DATA_HOME:-$HOME/.local/share}/applications/$PROGRAM.desktop" ]; then
  "$OUT/einrichten.sh" --menu-only
fi

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
echo "Published: KeeMesh $version in $OUT"
