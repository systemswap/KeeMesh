#!/usr/bin/env bash
# Looks whether there is something new about the file format (KDBX-19, TEST-04): another
# schema or another text of the specification.
#
#   tools/format-watch.sh            downloads both files and compares them
#   tools/format-watch.sh <folder>   compares the files that are in the folder already
#
# The tables of the tests are written for one state of the specification. A new element
# in it would be kept by the program and shown nowhere, and nobody would notice. So this
# says when the state is another one. It does not say what has changed: that is read.
#
# The schema describes the document inside a file. The header of a file, the ways of the
# encryption and of the key derivation and the number of the version are described in the
# text alone, so both are compared.
#
# The program itself never asks for any of this. Only this script does, where the
# developers run it.
set -euo pipefail
export LC_ALL=C

# What the tests are written for: the checksum of the text of the specification, as `text`
# below prints it. After a change, compare the new text and the new schema with the tables
# of the tests first (tests/document/conformance in the core), then change the value here
# and those in tools/kdbx-schema.sh.
specification=38aa235c9dcc53817bd4aa38b91941ebff9902db92cf89fdc73ec225ced9ee62

schema_address=https://keepass.info/help/download/KDBX_XML.xsd
specification_address=https://keepass.info/help/kb/kdbx.html

here=$(cd "$(dirname "$0")" && pwd)

# The text of a page without its markup, so that a new layout of the site is no news, and
# without the line of the copyright, which changes with every year.
text() {
    tr '\r\n' '  ' <"$1" | sed -e 's/<[^>]*>/\n/g' |
        sed -e 's/[[:space:]]\{1,\}/ /g' -e 's/^ //' -e 's/ $//' |
        { grep -v -e '^$' -e '^Copyright ' || true; }
}

if [[ $# -gt 1 ]]; then
    echo "usage: $0 [folder]" >&2
    exit 2
fi
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
if [[ $# -eq 1 ]]; then
    folder=$1
    for file in KDBX_XML.xsd kdbx.html; do
        if [[ ! -f $folder/$file ]]; then
            echo "Error: $folder/$file is missing, so nothing was compared." >&2
            exit 1
        fi
    done
else
    folder=$work
    for address in "$schema_address" "$specification_address"; do
        if ! curl --fail --silent --show-error --location --proto '=https' --retry 3 \
            --max-time 120 --output "$folder/${address##*/}" "$address"; then
            echo "Error: $address could not be loaded, so nothing was compared." >&2
            exit 1
        fi
    done
fi

news=0
if ! "$here/kdbx-schema.sh" "$folder/KDBX_XML.xsd" "$work/corrected.xsd"; then
    echo "NEW: the schema ($schema_address)."
    news=1
fi
found=$(text "$folder/kdbx.html" | sha256sum | cut -d' ' -f1)
if [[ $found != "$specification" ]]; then
    echo "NEW: the text of the specification ($specification_address), checksum $found."
    news=1
fi
if [[ $news -ne 0 ]]; then
    echo "Read what is new, compare it with the tables of the tests, and then change the" >&2
    echo "values in $0 and in tools/kdbx-schema.sh." >&2
    exit 1
fi
echo "Nothing new: the schema and the text of the specification."
