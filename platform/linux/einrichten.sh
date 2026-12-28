#!/usr/bin/env bash
# Adds KeeMesh to the application menu of the logged-in user, with its icon, and makes it the
# default program for KeePass databases (.kdbx): a double-click in the file manager opens
# them in KeeMesh. Other programs stay available there under "Open with ...".
#
#   ./einrichten.sh               everything
#   ./einrichten.sh --menu-only   the menu entry and the icon; the default program stays as
#                                 it is, whatever the user has chosen since
#
# Needs no root rights. Only the menu entry, the icon and the description of the file type
# are copied. The entry points to the AppImage in this folder or, if there is none, to the
# plain program in this folder. If the folder is moved, run this script again.
#
# Undo: ./entfernen.sh
set -euo pipefail

# ------------------------------------------------------------------ values of the program
NAME="KeeMesh"
# Window class of the program. The desktop shows the icon of a running window only if the
# file name of the entry and StartupWMClass are equal to it.
CLASS="KeeMesh"
PROGRAM="KeeMesh"                   # plain program; the AppImage is $PROGRAM-x86_64.AppImage
ICON="keemesh.svg"                  # next to this script
GENERIC_EN="Password Manager"
GENERIC_DE="Passwortmanager"
COMMENT_EN="KeePass-compatible password manager that keeps one database up to date on all devices"
COMMENT_DE="KeePass-kompatibler Passwortmanager, der eine Datenbank auf allen Geräten aktuell hält"
CATEGORIES="Utility;Security;"
KEYWORDS_EN="password;passwords;KeePass;kdbx;TOTP;"
KEYWORDS_DE="Passwort;Passwörter;KeePass;kdbx;TOTP;"
MIME_TYPE="application/x-keepass2"  # as in entfernen.sh
FORMER_ENTRIES=()                   # earlier file names of the entry, if it is ever renamed

# ------------------------------------------------------------------ messages
case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in
  de*) GERMAN=1 ;;
  *)   GERMAN=0 ;;
esac
# say <English> <German>
say() { if [ "$GERMAN" = 1 ]; then printf '%s\n' "$2"; else printf '%s\n' "$1"; fi; }

# ------------------------------------------------------------------ procedure
case "${1:-}" in
  "") SETS_DEFAULT=1 ;;
  --menu-only) SETS_DEFAULT=0 ;;
  *) sed -n '2,18p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2 ;;
esac

HERE="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")" && pwd)"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
TARGET="$DATA/applications"
ENTRY="$TARGET/$CLASS.desktop"

PROG="$HERE/$PROGRAM-x86_64.AppImage"
[ -f "$PROG" ] || PROG="$HERE/$PROGRAM"
if [ ! -f "$PROG" ]; then
  say "Error: program not found: $PROG" "Fehler: Programm nicht gefunden: $PROG" >&2
  exit 1
fi
chmod +x "$PROG"

# An AppImage cannot start without FUSE 2, and it cannot report that itself.
if [[ "$PROG" == *.AppImage ]] && ! { [ -e /usr/lib/x86_64-linux-gnu/libfuse.so.2 ] || [ -e /usr/lib64/libfuse.so.2 ] || [ -e /usr/lib/libfuse.so.2 ]; }; then
  say "Note: AppImages need FUSE 2, which is missing. Install it with:" \
      "Hinweis: Für AppImages fehlt FUSE 2. Installieren mit:" >&2
  echo "  Debian/Ubuntu: sudo apt install libfuse2t64   (libfuse2)" >&2
  echo "  Fedora:        sudo dnf install fuse-libs" >&2
fi

# The icon goes into the icon theme of the user; its ending decides the subfolder.
ICON_NAME="${CLASS,,}"
case "$ICON" in
  *.svg) ICON_TARGET="$DATA/icons/hicolor/scalable/apps/$ICON_NAME.svg" ;;
  *)     ICON_TARGET="$DATA/icons/hicolor/256x256/apps/$ICON_NAME.png" ;;
esac
if [ -f "$HERE/$ICON" ] && ! cmp -s "$HERE/$ICON" "$ICON_TARGET"; then
  install -Dm644 "$HERE/$ICON" "$ICON_TARGET"
  command -v gtk-update-icon-cache > /dev/null 2>&1 && gtk-update-icon-cache -f -t "$DATA/icons/hicolor" > /dev/null 2>&1 || true
fi

# Exec in quotation marks (paths with spaces), special characters escaped as the Desktop
# Entry Specification demands.
ESCAPED="$(printf '%s' "$PROG" | sed -e 's/\\/\\\\\\\\/g' -e 's/["`$]/\\\\&/g' -e 's/%/%%/g')"

mkdir -p "$TARGET"
# The desktop keeps using a changed Exec line under an old file name: remove earlier names.
for former in "${FORMER_ENTRIES[@]}"; do
  [ "$TARGET/$former" = "$ENTRY" ] || rm -f -- "$TARGET/$former"
done

NEW="$(mktemp --suffix=.desktop)"
trap 'rm -f -- "$NEW"' EXIT
{
  echo "[Desktop Entry]"
  echo "Type=Application"
  echo "Name=$NAME"
  echo "GenericName=$GENERIC_EN"
  echo "GenericName[de]=$GENERIC_DE"
  echo "Comment=$COMMENT_EN"
  echo "Comment[de]=$COMMENT_DE"
  # %f: one database per call.
  echo "Exec=\"$ESCAPED\" %f"
  echo "Icon=$ICON_NAME"
  echo "Terminal=false"
  echo "StartupNotify=true"
  echo "StartupWMClass=$CLASS"
  echo "Categories=$CATEGORIES"
  echo "Keywords=$KEYWORDS_EN"
  echo "Keywords[de]=$KEYWORDS_DE"
  echo "MimeType=$MIME_TYPE;"
} > "$NEW"

# Write only if the content changes: the desktop remembers sorting and folders by file name.
if cmp -s "$NEW" "$ENTRY"; then
  say "Menu entry unchanged: $ENTRY" "Menüeintrag unverändert: $ENTRY"
else
  if command -v desktop-file-validate > /dev/null 2>&1; then
    desktop-file-validate --no-hints "$NEW" ||
      say "Note: desktop-file-validate reports something (see above)." \
          "Hinweis: desktop-file-validate meldet etwas (siehe oben)." >&2
  fi
  install -m 644 "$NEW" "$ENTRY"
  command -v update-desktop-database > /dev/null 2>&1 && update-desktop-database -q "$TARGET" || true
  say "Done: $NAME is now in the application menu." "Eingetragen: $NAME steht jetzt im Anwendungsmenü."
fi

# ------------------------------------------------------------------ default for .kdbx files
# Without another program for KeePass databases the system does not know the file type.
describe_type() {
  local target="$DATA/mime/packages/$ICON_NAME.xml" new
  new='<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="'"$MIME_TYPE"'">
    <comment>KeePass database</comment>
    <comment xml:lang="de">KeePass-Datenbank</comment>
    <glob pattern="*.kdbx"/>
  </mime-type>
</mime-info>'
  if [ "$(cat "$target" 2> /dev/null)" != "$new" ]; then
    mkdir -p "$(dirname "$target")"
    printf '%s\n' "$new" > "$target"
    command -v update-mime-database > /dev/null 2>&1 && update-mime-database "$DATA/mime" || true
  fi
}

default_program() { xdg-mime query default "$MIME_TYPE" 2> /dev/null || true; }

if [ "$SETS_DEFAULT" = 1 ]; then
  describe_type
  if command -v xdg-mime > /dev/null 2>&1; then
    BEFORE="$(default_program)"
    xdg-mime default "$CLASS.desktop" "$MIME_TYPE" || true
    if [ "$(default_program)" = "$CLASS.desktop" ]; then
      say "Done: .kdbx files are opened with $NAME from now on." \
          "Eingetragen: .kdbx-Dateien werden ab jetzt mit $NAME geöffnet."
      if [ -n "$BEFORE" ] && [ "$BEFORE" != "$CLASS.desktop" ]; then
        say "Before, it was $BEFORE. Back to it: xdg-mime default $BEFORE $MIME_TYPE" \
            "Vorher war es $BEFORE. Zurück dorthin: xdg-mime default $BEFORE $MIME_TYPE"
      fi
    else
      say "Note: $NAME could not be made the default for .kdbx files. Choose it in the file manager under \"Open with ...\"." \
          "Hinweis: $NAME ließ sich nicht als Standard für .kdbx-Dateien festlegen. Wählen Sie es im Dateimanager unter „Öffnen mit …“." >&2
    fi
  else
    say "Note: xdg-mime is missing, so the default for .kdbx files stays as it is. Install it with:" \
        "Hinweis: xdg-mime fehlt, der Standard für .kdbx-Dateien bleibt deshalb, wie er ist. Installieren mit:" >&2
    echo "  Debian/Ubuntu: sudo apt install xdg-utils" >&2
    echo "  Fedora:        sudo dnf install xdg-utils" >&2
  fi
fi
say "Undo: $HERE/entfernen.sh" "Rückgängig: $HERE/entfernen.sh"
