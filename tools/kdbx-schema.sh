#!/usr/bin/env bash
# Prepares the XML schema of the format for the tests (KDBX-19, TEST-04).
#
#   tools/kdbx-schema.sh <downloaded file> <new file>
#
# The schema belongs to the author of the original and is not part of this
# repository. It is the file https://keepass.info/help/download/KDBX_XML.xsd.
# The new file is the one that KEEMESH_KDBX_SCHEMA has to name.
#
# The pattern for colours begins with \u0023 for the sign "#". Regular
# expressions of XML Schema have no such escape (XML Schema part 2, appendix
# F), and xmllint refuses the whole schema because of it. This one place is
# corrected, and the lines get the ends of this system. Nothing else changes.
set -euo pipefail

# The version of the schema for which the tests are written. If the author
# publishes another one, the tables of the tests have to be compared with it
# first, and then both numbers change.
downloaded=4080746b49df6538d4d026f024bb1905be337ad11cecea81e897eeb7646d2028
corrected=6a9c8e9e526516fda94af7eb8a68d2f530dd2f1a9152921096d736dcbb0f7f76

if [[ $# -ne 2 ]]; then
    echo "usage: $0 <downloaded file> <new file>" >&2
    exit 2
fi

check() {
    if ! echo "$1  $2" | sha256sum --check --status; then
        echo "$2 is another version of the schema than the one the tests know." >&2
        exit 1
    fi
}

check "$downloaded" "$1"
tr -d '\r' <"$1" | sed 's/\\u0023/#/' >"$2"
check "$corrected" "$2"
