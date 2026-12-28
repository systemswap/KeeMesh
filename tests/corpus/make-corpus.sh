#!/usr/bin/env bash
# Creates the test databases with the installed keepassxc-cli.
#
# Usage: make-corpus.sh <new output folder>
#
# Writes *.kdbx, keys/*, exports/*.xml, passwords.tsv and attachments.tsv; see
# README.md next to this script. All data and passwords are invented. Every
# run gives other bytes, because the salts are random.
#
# The script never deletes or replaces anything: the folder must not exist.
set -euo pipefail

if [ $# -ne 1 ]; then
	echo "usage: $0 <new output folder>" >&2
	exit 2
fi
if [ -e "$1" ]; then
	echo "$1 exists already, choose another output folder" >&2
	exit 1
fi
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
mkdir -p "$1/keys" "$1/exports"
out=$(cd "$1" && pwd)
log=$work/last.log
password='Invented corpus passphrase ä€ 1'
printf '# file\tpassword\tkey file; "-" means none\n' >"$out/passwords.tsv"
printf '# file\tentry\tattachment\tSHA-256\n' >"$out/attachments.tsv"

# The tool must not read or write the settings of the user.
cli() {
	HOME=$work XDG_CONFIG_HOME=$work/config XDG_CACHE_HOME=$work/cache LC_ALL=C.UTF-8 \
		keepassxc-cli "$@"
}

# finish <name> pw|key|both [key file] [no-export]
# Notes the key and stores what the tool exports.
finish() {
	local name=$1 kind=$2 key=${3:-} args=(-q -f xml) pw=$password
	if [ "$kind" = key ]; then
		pw=-
		args+=(--no-password)
	fi
	if [ "$kind" != pw ]; then args+=(-k "$out/keys/$key"); fi
	printf '%s\t%s\t%s\n' "$name.kdbx" "$pw" "${key:--}" >>"$out/passwords.tsv"
	if [ "${4:-}" != no-export ]; then
		printf '%s\n' "$password" |
			cli export "${args[@]}" "$out/$name.kdbx" >"$out/exports/$name.xml" 2>"$log"
	fi
}

# import <xml> <name> pw|key|both [key file] [no-export]
import() {
	local xml=$1 name=$2 kind=$3 key=${4:-} args=(-q -t 100)
	if [ "$kind" != key ]; then args+=(-p); fi
	if [ "$kind" != pw ]; then args+=(--set-key-file "$out/keys/$key"); fi
	printf '%s\n%s\n' "$password" "$password" |
		cli import "${args[@]}" "$xml" "$out/$name.kdbx" >/dev/null 2>"$log"
	finish "$name" "$kind" "$key" "${5:-}"
}

# attachment <name of the database> <entry> <attachment>
attachment() {
	# Not to the standard output: the tool changes bytes there that are no text.
	local file
	file=$(mktemp -u "$work/attachment-XXXXXX")
	printf '%s\n' "$password" |
		cli attachment-export -q "$out/$1.kdbx" "$2" "$3" "$file" >/dev/null 2>"$log"
	printf '%s\t%s\t%s\t%s\n' "$1.kdbx" "$2" "$3" "$(sha256sum "$file" | cut -c1-64)" \
		>>"$out/attachments.tsv"
}

# edit <database> <second line of input, may be empty> <command> <arguments>
# DB among the arguments stands for the database.
edit() {
	local db=$1 second=$2 args=()
	shift 2
	for arg in "$@"; do
		if [ "$arg" = DB ]; then args+=("$db"); else args+=("$arg"); fi
	done
	if ! printf '%s\n%s\n' "$password" "$second" | cli "${args[@]}" >/dev/null 2>"$log"; then
		echo "keepassxc-cli ${args[0]} failed: $(cat "$log")" >&2
		return 1
	fi
}

# --- key files in every form -------------------------------------------------
keys=$out/keys
printf '%s' '0123456789abcdefghijklmnopqrstuv' >"$keys/raw32.keyfile"
printf '%s' '000102030405060708090A0B0C0D0E0F101112131415161718191a1b1c1d1e1f' >"$keys/hex64.keyfile"
printf 'Any file can serve as a key file. This one is invented.\n' >"$keys/any-file.keyfile"
printf '<?xml version="1.0" encoding="utf-8"?>\n<KeyFile><Meta><Version>1.00</Version></Meta><Key><Data>%s</Data></Key></KeyFile>\n' \
	"$(printf %s 'invented-32-byte-key-for-xml-v1!' | base64)" >"$keys/xml-v1.keyfile"
v2='invented-32-byte-key-for-xml-v2!'
v2_hex=$(printf %s "$v2" | od -An -v -tx1 | tr -d ' \n' | tr a-f A-F)
v2_hash=$(printf %s "$v2" | sha256sum | cut -c1-8 | tr a-f A-F)
spaced() { printf %s "$1" | sed 's/......../& /g; s/ $//'; }
xml_v2() { # <hash>
	printf '<?xml version="1.0" encoding="utf-8"?>\n<KeyFile>\n\t<Meta>\n\t\t<Version>2.0</Version>\n\t</Meta>\n\t<Key>\n\t\t<Data Hash="%s">\n\t\t\t%s\n\t\t\t%s\n\t\t</Data>\n\t</Key>\n</KeyFile>\n' \
		"$1" "$(spaced "${v2_hex:0:32}")" "$(spaced "${v2_hex:32}")"
}
xml_v2 "$v2_hash" >"$keys/xml-v2.keyfile"
# The key of xml-v2.keyfile with a hash that does not fit. Must be refused.
xml_v2 00000000 >"$keys/xml-v2-wrong-hash.keyfile"

# --- content of every kind, imported by the tool -------------------------------
import "$here/source/classic.xml" kdbx31-password pw
import "$here/source/classic.xml" kdbx31-both both xml-v2.keyfile
import "$here/source/classic.xml" kdbx31-keyfile-only key xml-v2.keyfile
import "$here/source/rich.xml" kdbx41-password pw
import "$here/source/rich.xml" kdbx41-both both xml-v2.keyfile
import "$here/source/rich.xml" kdbx41-keyfile-only key xml-v2.keyfile
for key in raw32 hex64 any-file xml-v1; do
	import "$here/source/classic.xml" "keyfile-$key" both "$key.keyfile"
done
attachment kdbx31-password '/Example Shop' contract.txt
attachment kdbx41-password '/Internet/Example Bank' contract.txt
attachment kdbx41-password '/Internet/Example Bank' all-bytes.bin
attachment kdbx41-password '/Internet/Example Bank' recovery.txt
attachment kdbx41-password '/Internet/E-Mail & Chat/Example Mail' shared.txt

# A readable field with 1 MiB and a protected one with 100 KiB.
long() { head -c "$1" /dev/zero | tr '\0' 'x'; }
{
	sed '/^\t\t\t<Entry>/,$d' "$here/source/classic.xml"
	printf '<Entry><UUID>%s</UUID><IconID>0</IconID>' "$(printf %s 'entry-long---001' | base64)"
	printf '<String><Key>Title</Key><Value>Long fields</Value></String>'
	printf '<String><Key>Notes</Key><Value>'
	long 1048576
	printf '</Value></String><String><Key>Long secret</Key><Value ProtectInMemory="True">'
	long 102400
	printf '</Value></String></Entry></Group></Root></KeePassFile>\n'
} >"$work/long.xml"
import "$work/long.xml" long-fields pw '' no-export

# --- a database made and edited with the tool ----------------------------------
# History, recycle bin, attachments, a moved and a deleted entry.
db=$out/edited.kdbx
printf '%s\n%s\n' "$password" "$password" | cli db-create -q -t 100 -p "$db" >/dev/null 2>"$log"
edit "$db" '' mkdir -q DB Work
edit "$db" '' mkdir -q DB Work/Mail
edit "$db" first-invented add -q -u user@example.org --url https://a.example.org -p DB 'Work/Entry A'
edit "$db" other-invented add -q -u b@example.org -p DB 'Entry B'
edit "$db" second-invented edit -q -u changed@example.org -p DB 'Work/Entry A'
edit "$db" '' attachment-import -q DB 'Work/Entry A' note.txt "$keys/any-file.keyfile"
edit "$db" '' attachment-import -q DB 'Work/Entry A' key.bin "$keys/raw32.keyfile"
edit "$db" '' mv -q DB 'Work/Entry A' Work/Mail
# The first removal moves to the recycle bin, the second one deletes for good.
edit "$db" '' rm -q DB 'Entry B'
edit "$db" '' rm -q DB 'Recycle Bin/Entry B'
finish edited pw
attachment edited '/Work/Mail/Entry A' note.txt
attachment edited '/Work/Mail/Entry A' key.bin

# --- every cipher and key derivation -------------------------------------------
# The tool has no option for them, but it keeps what it finds in a file. So a
# test writes a first version of each file, and the tool adds an entry, which
# makes it write the whole file anew.
KEEMESH_SEED_FOLDER=$out KEEMESH_SEED_PASSWORD=$password \
	cargo test --quiet --manifest-path "$here/../../Cargo.toml" -p keemesh-core --test file_layer \
	-- --ignored --exact corpus::write_seed_files >"$log" 2>&1 || {
	cat "$log" >&2
	exit 1
}
while read -r name; do
	edit "$out/$name.kdbx" added-invented add -q -u added@example.org -p DB 'Added by the other program'
	finish "$name" pw
done <"$out/seeds.txt"
rm "$out/seeds.txt"

echo "$(find "$out" -name '*.kdbx' | wc -l) databases in $out"
echo "temporary files are in $work"
