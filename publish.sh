#!/usr/bin/env bash
# Builds KeeMesh for release and puts the result into published/ next to this script.
#
#   ./publish.sh linux      the program for Linux (x86_64) in published/linux-x64/, plain and as AppImage
#   ./publish.sh windows    the program for Windows 10 and 11 (x86_64) in published/windows-x64/
#
# Next to the program lie the licence texts, and for Linux its icon and the two scripts that add
# it to the application menu and remove it again (einrichten.sh, entfernen.sh). Each run replaces
# what an earlier run has put there. Nothing is installed, and no tool involved sends usage data.
# Both are built under Linux; the one for Windows needs the compiler of mingw-w64. The tool that packs
# the AppImage and the part that starts it are downloaded once, into the cache of the user.
set -euo pipefail

HERE="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")" && pwd)"
PROGRAM="KeeMesh"

SYSTEM="${1:-}"
if { [ "$SYSTEM" != linux ] && [ "$SYSTEM" != windows ]; } || [ $# -ne 1 ]; then
  sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//' >&2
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

# Tools of the AppImage project (MIT), pinned to what was checked. What is in the runtime, and
# under which licences, is in platform/linux/appimage/NOTICES.md.
APPIMAGE_TOOLS="${XDG_CACHE_HOME:-$HOME/.cache}/keemesh-build/appimage"
if [ "$SYSTEM" = linux ]; then
  "$HERE/tools/fetch-checked.sh" https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
    ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 "$APPIMAGE_TOOLS"
  "$HERE/tools/fetch-checked.sh" https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d "$APPIMAGE_TOOLS"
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
  # GNU ld before 2.44 treats the distance to a variable of a thread as an address, so that Windows
  # moves it together with the program: it would crash with its first instructions. The entries for
  # real addresses have 64 bits (https://github.com/rust-lang/rust/issues/168322).
  if "$MINGW-objdump" -p "$built" | grep HIGHLOW > /dev/null; then
    echo "Error: $("$MINGW-ld" --version | head -n 1) makes a program that crashes when it starts." >&2
    echo "2.44 or a newer one is needed. Nothing was published." >&2
    exit 1
  fi
  # Without the tool for it, cargo builds the program all the same and only warns.
  if ! grep -a -q longPathAware "$built"; then
    echo "Error: the program has no icon, no version and no manifest. Nothing was published." >&2
    exit 1
  fi
fi

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"

if [ "$SYSTEM" = linux ]; then
  # One file with the same program. It starts directly, without a script that changes its environment.
  image="$(mktemp -d "$CARGO_TARGET_DIR/appimage-XXXXXX")"
  trap 'rm -rf -- "$image"' EXIT
  content="$image/content"
  papers="$content/usr/share/doc/keemesh"
  mkdir -p "$papers"
  install -Dm755 "$built" "$content/usr/bin/$PROGRAM"
  ln -s "usr/bin/$PROGRAM" "$content/AppRun"
  install -m 644 assets/icon/keemesh.svg "$content/keemesh.svg"
  ln -s keemesh.svg "$content/.DirIcon"
  install -m 644 LICENSE THIRD-PARTY-NOTICES.md "$papers/"
  cp -r licenses "$papers/licenses"
  cp -r platform/linux/appimage "$papers/appimage"
  # Shown by programs that add AppImages to the menu. einrichten.sh writes an entry of its own.
  printf '%s\n' "[Desktop Entry]" "Type=Application" "Name=$PROGRAM" "GenericName=Password Manager" \
    "GenericName[de]=Passwortmanager" "Exec=$PROGRAM %f" "Icon=keemesh" "Terminal=false" \
    "StartupWMClass=$PROGRAM" "Categories=Utility;Security;" "MimeType=application/x-keepass2;" \
    > "$content/$PROGRAM.desktop"
  chmod -R u=rwX,go=rX "$content"
  chmod +x "$APPIMAGE_TOOLS/appimagetool-x86_64.AppImage"
  if ! ARCH=x86_64 VERSION="$version" "$APPIMAGE_TOOLS/appimagetool-x86_64.AppImage" --appimage-extract-and-run \
    --no-appstream --runtime-file "$APPIMAGE_TOOLS/runtime-x86_64" "$content" "$image/$PROGRAM.AppImage" \
    > "$image/log" 2>&1; then
    cat "$image/log" >&2
    echo "Error: the AppImage could not be packed. Nothing was published." >&2
    exit 1
  fi
fi

mkdir -p "$OUT"
rm -rf -- "$OUT/$PROGRAM" "$OUT/$PROGRAM-x86_64.AppImage" "$OUT/$PROGRAM.exe" "$OUT/einrichten.sh" "$OUT/entfernen.sh" "$OUT/keemesh.svg" \
  "$OUT/LICENSE" "$OUT/THIRD-PARTY-NOTICES.md" "$OUT/licenses"
if [ "$SYSTEM" = windows ]; then
  install -m 755 "$built" "$OUT/$PROGRAM.exe"
else
  install -m 755 "$built" "$OUT/$PROGRAM"
  install -m 755 "$image/$PROGRAM.AppImage" "$OUT/$PROGRAM-x86_64.AppImage"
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

echo "Published: KeeMesh $version in $OUT"
