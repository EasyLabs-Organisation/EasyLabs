#!/usr/bin/env bash
# Writes the list of the files of a package to the standard output: the path, the size and the
# SHA-256 checksum of each, in the form crates/easylabs-update/src/package.rs reads. An update of
# EasyLabs replaces the files of this list and no others, and sees by the checksums which of them
# somebody changed. package.sh and package-macos.sh call it; package.ps1 writes the list itself.
#
#   bash tools/package/file-list.sh <folder> <version> <system> [<path to leave out>...]
#
# Exit codes: 0 done, 1 something is missing, or the folder holds what no package may hold.
set -euo pipefail
export LC_ALL=C
stop() { echo "file-list.sh: $1" >&2; exit 1; }
[ $# -ge 3 ] && [ -d "$1" ] || stop 'the folder, the version or the system is missing'
folder=$1
version=$2
system=$3
shift 3
# Linux has the first program, a Mac the second.
if command -v sha256sum > /dev/null; then checksum() { sha256sum; }; else checksum() { shasum -a 256; }; fi
# The names EasyLabs takes from a package.
plain='^[0-9A-Za-z_+.-]+(/[0-9A-Za-z_+.-]+)*$'

cd "$folder"
files=''
between=''
while IFS= read -r path; do
  path=${path#./}
  for left_out in "$@"; do
    [ "$path" != "$left_out" ] || continue 2
  done
  [ -f "$path" ] && [ ! -L "$path" ] || stop "$path is no plain file"
  [[ $path =~ $plain ]] || stop "$path is a name EasyLabs would not take from a package"
  sum=$(checksum < "$path")
  files+="$between    { \"path\": \"$path\", \"bytes\": $(($(wc -c < "$path"))), \"sha256\": \"${sum%% *}\" }"
  between=$',\n'
done < <(find . ! -type d | sort)
[ -n "$files" ] || stop 'the folder holds no file'
printf '{\n  "schema_version": 1,\n  "version": "%s",\n  "system": "%s",\n  "files": [\n%s\n  ]\n}\n' "$version" "$system" "$files"
