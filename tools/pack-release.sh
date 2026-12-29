#!/usr/bin/env bash
# Packs what publish.sh has built into the files of a release (REL-01, REL-02, REL-06).
#
#   tools/pack-release.sh <folder>
#
# Needs published/linux-x64/ and published/windows-x64/ of the same version. Into the folder come:
#
#   KeeMesh-<version>-windows-x64.zip     KeeMesh.exe with its licence texts
#   KeeMesh-<version>-linux-x64.tar.gz    the AppImage with its licence texts and the two scripts
#   KeeMesh-<version>-appimage-runtime-sources.tar.gz
#                                         the source code that the licence of libfuse asks for, see
#                                         platform/linux/appimage/NOTICES.md
#   SHA256SUMS, notes.md                  the checksums, and the text of the release with them
#
# The archives name no user and no group of the computer that has packed them, and no time but
# that of the commit, so the same programs always give the same archives.
set -euo pipefail

HERE="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/.." && pwd)"
OUT="$(realpath -m -- "${1:?folder}")"
LINUX="$HERE/published/linux-x64" WINDOWS="$HERE/published/windows-x64"
cd "$HERE"
VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
TIME="$(git log -1 --format=%ct)"
NAME="KeeMesh-$VERSION"

stop() { echo "Error: $1" >&2; exit 1; }

[ "$("$LINUX/KeeMesh-x86_64.AppImage" --appimage-extract-and-run --version)" = "KeeMesh $VERSION" ] ||
  stop "the AppImage has another version"
# The version is in the properties of the file, with two bytes for each letter.
python3 -I - "$WINDOWS/KeeMesh.exe" "$VERSION" <<'P' || stop "the program for Windows has another version"
import sys
content = open(sys.argv[1], "rb").read()
sys.exit(not all(text.encode("utf-16-le") in content for text in ("ProductVersion", sys.argv[2] + "\0")))
P

mkdir -p "$OUT"
work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT

archive() { # <folder in work> <file>
  tar -C "$work/$1" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$TIME" --mode='u+w,go-w' \
    -cf - "$NAME" | gzip -9n > "$OUT/$2"
}

# Linux. The plain program stays here: it is the same as the one in the AppImage.
mkdir -p "$work/linux/$NAME"
cp -r "$LINUX/KeeMesh-x86_64.AppImage" "$LINUX/einrichten.sh" "$LINUX/entfernen.sh" "$LINUX/keemesh.svg" \
  "$LINUX/LICENSE" "$LINUX/THIRD-PARTY-NOTICES.md" "$LINUX/licenses" "$work/linux/$NAME/"
cp -r platform/linux/appimage "$work/linux/$NAME/licenses/appimage"
archive linux "$NAME-linux-x64.tar.gz"

# Windows
mkdir -p "$work/windows/$NAME"
cp -r "$WINDOWS/KeeMesh.exe" "$WINDOWS/LICENSE" "$WINDOWS/THIRD-PARTY-NOTICES.md" "$WINDOWS/licenses" \
  "$work/windows/$NAME/"
python3 -I - "$work/windows" "$OUT/$NAME-windows-x64.zip" "$TIME" <<'P'
import pathlib, sys, time, zipfile
root, target, moment = pathlib.Path(sys.argv[1]), sys.argv[2], time.gmtime(int(sys.argv[3]))
with zipfile.ZipFile(target, "w") as archive:
    for path in sorted(path for path in root.rglob("*") if path.is_file()):
        entry = zipfile.ZipInfo(path.relative_to(root).as_posix(), moment[:6])
        entry.external_attr = 0o644 << 16
        archive.writestr(entry, path.read_bytes(), zipfile.ZIP_DEFLATED, 9)
P

# The source code of the part that starts the AppImage
sources="$work/sources/$NAME/appimage-runtime-sources"
mkdir -p "$sources"
cp platform/linux/appimage/NOTICES.md "$sources/"
cache="${XDG_CACHE_HOME:-$HOME/.cache}/keemesh-build/appimage/sources"
while read -r address checksum name; do
  tools/fetch-checked.sh "$address" "$checksum" "$cache"
  cp "$cache/${address##*/}" "$sources/$name"
done <<'L'
https://github.com/libfuse/libfuse/releases/download/fuse-3.15.0/fuse-3.15.0.tar.xz 70589cfd5e1cff7ccd6ac91c86c01be340b227285c5e200baa284e401eea2ca0 fuse-3.15.0.tar.xz
https://github.com/vasi/squashfuse/archive/0.5.2.tar.gz db0238c5981dabbd80ee09ae15387f390091668ca060a7bc38047912491443d3 squashfuse-0.5.2.tar.gz
https://github.com/AppImage/type2-runtime/archive/refs/tags/20251108.tar.gz 4c4f6df4647c9f01f871d7edd3716d8aeeffda9d22ffbebe3fccd95a6ab52c95 type2-runtime-20251108.tar.gz
L
archive sources "$NAME-appimage-runtime-sources.tar.gz"

# A path of the computer that has built it is in none of them.
for file in "$OUT/$NAME"-*; do
  case "$file" in *.zip) unzip -p "$file" ;; *) gzip -dc "$file" ;; esac > "$work/content"
  if grep -a -q -F -- "$HOME" "$work/content"; then stop "${file##*/} holds a path of this computer"; fi
done

(cd "$OUT" && sha256sum "$NAME-windows-x64.zip" "$NAME-linux-x64.tar.gz" \
  "$NAME-appimage-runtime-sources.tar.gz" > SHA256SUMS)
sed -e "s/@VERSION@/$VERSION/g" -e "/^@SUMS@\$/{r $OUT/SHA256SUMS" -e "d}" .github/release-notes.md > "$OUT/notes.md"
echo "Packed: KeeMesh $VERSION in $OUT"
