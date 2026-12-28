#!/usr/bin/env bash
# Removes what ./einrichten.sh has set up: the menu entry, the icon, the description of the
# file type and KeeMesh as the default program for .kdbx files. Another program for them
# takes over again. The program folder, the settings and the databases stay untouched.
set -euo pipefail

# ------------------------------------------------------------------ values of the program
CLASS="KeeMesh"                     # as in einrichten.sh
MIME_TYPE="application/x-keepass2"  # as in einrichten.sh
FORMER_ENTRIES=()                   # as in einrichten.sh

# ------------------------------------------------------------------ procedure
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
TARGET="$DATA/applications"
ICON_NAME="${CLASS,,}"

rm -f -- "$TARGET/$CLASS.desktop"
for former in "${FORMER_ENTRIES[@]}"; do rm -f -- "$TARGET/$former"; done
rm -f -- "$DATA/icons/hicolor/scalable/apps/$ICON_NAME.svg" "$DATA/icons/hicolor/256x256/apps/$ICON_NAME.png"

# Only the own entry goes: the user can have chosen another program since.
CHOICES="${XDG_CONFIG_HOME:-$HOME/.config}/mimeapps.list"
if [ -f "$CHOICES" ] && grep -q -E "^$MIME_TYPE=(.*;)?$CLASS\.desktop(;|\$)" "$CHOICES"; then
  sed -i --follow-symlinks -E \
    -e "s#^($MIME_TYPE=)(.*;)?$CLASS\.desktop(;|\$)#\1\2#" -e "\#^$MIME_TYPE=\$#d" "$CHOICES"
fi
if [ -f "$DATA/mime/packages/$ICON_NAME.xml" ]; then
  rm -f -- "$DATA/mime/packages/$ICON_NAME.xml"
  command -v update-mime-database > /dev/null 2>&1 && update-mime-database "$DATA/mime" || true
fi
command -v update-desktop-database > /dev/null 2>&1 && update-desktop-database -q "$TARGET" || true
command -v gtk-update-icon-cache > /dev/null 2>&1 && gtk-update-icon-cache -f -t "$DATA/icons/hicolor" > /dev/null 2>&1 || true

case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in
  de*) echo "Menüeintrag und Verknüpfung entfernt. Programmordner, Einstellungen und Datenbanken bleiben." ;;
  *)   echo "Menu entry and file association removed. The program folder, the settings and the databases stay." ;;
esac
