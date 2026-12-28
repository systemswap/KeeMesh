#!/usr/bin/env bash
# Removes the menu entry and the icon that ./einrichten.sh has set up. The program folder,
# the settings and the databases stay untouched.
set -euo pipefail

# ------------------------------------------------------------------ values of the program
CLASS="KeeMesh"                     # as in einrichten.sh
FORMER_ENTRIES=()                   # as in einrichten.sh

# ------------------------------------------------------------------ procedure
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
TARGET="$DATA/applications"
ICON_NAME="${CLASS,,}"

rm -f -- "$TARGET/$CLASS.desktop"
for former in "${FORMER_ENTRIES[@]}"; do rm -f -- "$TARGET/$former"; done
rm -f -- "$DATA/icons/hicolor/scalable/apps/$ICON_NAME.svg" "$DATA/icons/hicolor/256x256/apps/$ICON_NAME.png"
command -v update-desktop-database > /dev/null 2>&1 && update-desktop-database -q "$TARGET" || true
command -v gtk-update-icon-cache > /dev/null 2>&1 && gtk-update-icon-cache -f -t "$DATA/icons/hicolor" > /dev/null 2>&1 || true

case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in
  de*) echo "Menüeintrag entfernt. Programmordner, Einstellungen und Datenbanken bleiben." ;;
  *)   echo "Menu entry removed. The program folder, the settings and the databases stay." ;;
esac
