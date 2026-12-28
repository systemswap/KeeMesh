#!/usr/bin/env bash
# Adds test databases that the original, KeePass 2.x, has written.
#
# Usage: make-corpus-original.sh <folder made by make-corpus.sh>
#
# Writes original-*.kdbx and exports/original-*.xml, what the original exports,
# and adds lines to passwords.tsv; see README.md next to this script. All data
# and passwords are invented. Every run gives other bytes, because the salts are
# random.
#
# KPScript, the scripting tool of KeePass, does the work. It is no part of
# this repository: KEEMESH_KPSCRIPT names a program that takes its arguments,
# for example tools/kpscript-mono.sh. The tool can neither create a database
# nor choose a cipher. So a test of KeeMesh writes a first version of most
# files, and the original opens it, changes it in every way it knows and
# writes the whole file anew.
#
# The script never replaces anything: the folder must not have such files.
set -euo pipefail

if [ $# -ne 1 ] || [ ! -f "$1/passwords.tsv" ]; then
	echo "usage: $0 <folder made by make-corpus.sh>" >&2
	exit 2
fi
if grep -q '^original-' "$1/passwords.tsv"; then
	echo "$1 has files of the original already" >&2
	exit 1
fi
tool=${KEEMESH_KPSCRIPT:?a program that takes the arguments of KPScript}
here=$(cd "$(dirname "$0")" && pwd)
out=$(cd "$1" && pwd)
work=$(mktemp -d)
log=$work/last.log
password='Invented corpus passphrase ä€ 1'
key_file=$out/keys/xml-v2.keyfile

# original <database> <key> <command> <arguments>
# The key is pw, key or both.
original() {
	local file=$1 kind=$2 command=$3 key=()
	shift 3
	if [ "$kind" != key ]; then key+=("-pw:$password"); fi
	if [ "$kind" != pw ]; then key+=("-keyfile:$key_file"); fi
	if ! "$tool" "-c:$command" "$file" "${key[@]}" "$@" >"$log" 2>&1; then
		echo "$command failed: $(cat "$log")" >&2
		return 1
	fi
}

# change <database> <title of an entry that is there>
# Everything that the original can do: a new entry, an earlier version, an
# entry in the recycle bin, a deleted object.
change() {
	local new='Added by the original'
	original "$1" pw AddEntry "-Title:$new" '-UserName:added@example.org' \
		'-Password:Invented-"<&>€😀' '-URL:https://added.example.org/?a=1&b=2' \
		$'-Notes:First line\n\tsecond line, ä 漢字 𝄞' '-setx-Icon:7' \
		'-setx-Expires:true' '-setx-ExpiryTime:2031-02-03T04:05:06Z'
	original "$1" pw EditEntry "-ref-Title:$2" -CreateBackup \
		'-set-Password:Invented by the original' '-set-Another field:a new one'
	original "$1" pw AddEntry '-Title:In the recycle bin' '-Password:invented'
	original "$1" pw MoveEntry '-ref-Title:In the recycle bin' '-GroupName:Recycle Bin'
	original "$1" pw AddEntry '-Title:Deleted' '-Password:invented'
	original "$1" pw DeleteEntry '-ref-Title:Deleted'
}

# finish <name> <key>
# Notes the key and stores what the original exports.
finish() {
	local kind=$2 pw=$password key=-
	original "$out/$1.kdbx" "$kind" Export '-Format:KeePass XML (2.x)' \
		"-OutFile:$out/exports/$1.xml"
	if [ "$kind" = key ]; then pw=-; fi
	if [ "$kind" != pw ]; then key=$(basename "$key_file"); fi
	printf '%s\t%s\t%s\n' "$1.kdbx" "$pw" "$key" >>"$out/passwords.tsv"
}

# --- every cipher and key derivation, every kind of key ------------------------
KEEMESH_SEED_FOLDER=$out KEEMESH_SEED_PASSWORD=$password \
	cargo test --quiet --manifest-path "$here/../../Cargo.toml" -p keemesh-core --test file_layer \
	-- --ignored --exact seeds::write_seed_files_for_the_original >"$log" 2>&1 || {
	cat "$log" >&2
	exit 1
}
while read -r name; do
	file=$out/$name.kdbx
	case $name in
	*kdbx40*) change "$file" 'Example Shop' ;;
	*) change "$file" 'Example Bank' ;;
	esac
	kind=pw
	case $name in
	*-both) kind=both change_key=("-newpw:$password" "-newkeyfile:$key_file") ;;
	*-keyfile-only) kind=key change_key=("-newkeyfile:$key_file") ;;
	esac
	if [ "$kind" != pw ]; then original "$file" pw ChangeMasterKey "${change_key[@]}"; fi
	finish "$name" "$kind"
done <"$out/seeds.txt"
rm "$out/seeds.txt"

# --- KDBX 3.1 ------------------------------------------------------------------
# The original writes it only as an export.
older='KeePass KDBX (2.34, Old Format)'
original "$out/original-kdbx40-aes256-aeskdf.kdbx" pw Export "-Format:$older" \
	"-OutFile:$out/original-kdbx31-password.kdbx"
finish original-kdbx31-password pw
original "$out/original-kdbx41-aes256-aeskdf-keyfile-only.kdbx" key Export "-Format:$older" \
	"-OutFile:$out/original-kdbx31-keyfile-only.kdbx"
finish original-kdbx31-keyfile-only key

# --- content that the original has read from XML -------------------------------
# In an empty database of the other tool, with a very long field.
file=$out/original-kdbx41-imported.kdbx
printf '%s\n%s\n' "$password" "$password" |
	HOME=$work XDG_CONFIG_HOME=$work/config XDG_CACHE_HOME=$work/cache LC_ALL=C.UTF-8 \
		keepassxc-cli db-create -q -t 100 -p "$file" >/dev/null 2>"$log"
original "$file" pw Import '-Format:KeePass XML (2.x)' "-File:$here/source/rich.xml" \
	-imp_Sync
original "$file" pw AddEntry '-Title:Very long' \
	"-Notes:$(head -c 40000 /dev/zero | tr '\0' 'x')"
change "$file" 'Example Bank'
finish original-kdbx41-imported pw

echo "$(find "$out" -name 'original-*.kdbx' | wc -l) databases of the original in $out"
echo "temporary files are in $work"
