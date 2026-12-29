#!/usr/bin/env bash
# Downloads a file once and makes sure that it is the one that was checked.
#
#   tools/fetch-checked.sh <address> <SHA-256> <folder>
#
# The file keeps the last part of the address as its name. If it is there already, only its
# checksum is compared. A file with another content is an error and is left where it is.
set -euo pipefail

address="$1" checksum="$2" folder="$3"
file="$folder/${address##*/}"
if [ ! -f "$file" ]; then
  mkdir -p "$folder"
  curl --fail --silent --show-error --location --proto '=https' --retry 3 --max-time 300 \
    --output "$file.part" "$address"
  mv -- "$file.part" "$file"
fi
if ! echo "$checksum  $file" | sha256sum --check --status; then
  echo "Error: $file is not the file that was checked." >&2
  exit 1
fi
