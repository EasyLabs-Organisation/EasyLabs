#!/usr/bin/env bash
# Puts a release build of EasyLabs for Linux (x86_64) together for people who do not build it
# themselves: one folder with everything that belongs together and a list of its files, a tar.gz
# file of it and the checksum of that file. Builds nothing, needs no network and replaces nothing.
# It is what package.ps1 is for Windows.
#
#   bash tools/package/package.sh [--for-trial] <folder with the programs> [<folder for the result>]
#
# Needed before, as docs/building.md describes: easylabs-gui and easylabs from linux-programs.sh
# and easylabs-worker from linux-worker.sh, together in one folder, and the licence bundle for
# Linux. The result goes to target/package by default; the folder and the tar.gz file of this
# version must not be there yet.
#
#   --for-trial  a package to walk through an update with (try-update.sh): its window takes
#                releases from this computer. It goes to target/package-trial and to nobody else.
#
# Exit codes: 0 done, 1 something is missing or does not fit.
set -euo pipefail
export LC_ALL=C
stop() { echo "package.sh: $1" >&2; exit 1; }
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
trial=''
if [ "${1:-}" = --for-trial ]; then trial=-trial; shift; fi
[ $# -ge 1 ] && [ -d "$1" ] || stop 'the folder with the programs is missing'
from=$(cd "$1" && pwd)
out=${2:-$root/target/package$trial}
version=$(sed -n '/^\[workspace\.package\]/,/^$/s/^version = "\([0-9A-Za-z.+-]*\)"$/\1/p' "$root/Cargo.toml")
[ -n "$version" ] || stop 'Cargo.toml names no version'
name=EasyLabs-$version-linux-x86_64
folder=$out/$name
archive=$folder.tar.gz
for made in "$folder" "$archive"; do
  [ ! -e "$made" ] || stop "$made is there already; move it away first"
done

# --- What goes in, checked before anything is written ----------------------------------------
# The newest C library a program may ask for. The window and the command line start on Ubuntu
# 22.04, the worker, which also computes on other machines, on older systems still.
newest() { if [ "$1" = easylabs-worker ]; then echo 2.28; else echo 2.35; fi; }
for program in easylabs-gui easylabs easylabs-worker; do
  file=$from/$program
  [ -f "$file" ] || stop "$program is missing in $from"
  # An ELF file for x86_64: its magic number, 64 bits, little endian, and machine 0x3E.
  start=$(od -An -v -tx1 -N20 "$file" | tr -d ' \n')
  [ "${start:0:12} ${start:36:4}" = '7f454c460201 3e00' ] || stop "$program is no program for Linux on x86_64"
  # Some file managers take a program that can lie anywhere in memory for a library, and then a
  # double click does nothing. The build script of the window sees to it that it is none.
  [ "$program" != easylabs-gui ] || [ "${start:32:4}" = 0200 ] || stop 'easylabs-gui is position-independent, so not every file manager starts it; see its build.rs'
  allowed=$(newest "$program")
  asks=$(objdump -T "$file" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -n 1 || true)
  [ "$(printf '%s\nGLIBC_%s\n' "$asks" "$allowed" | sort -V | tail -n 1)" = "GLIBC_$allowed" ] || stop "$program needs $asks, allowed is GLIBC_$allowed; see docs/building.md"
  # Only libraries every system has, in the same version everywhere. OpenSSL is none of them, so
  # linux-programs.sh builds it in. What the window draws with, it looks for when it starts.
  others=$(objdump -p "$file" | awk '$1 == "NEEDED" {print $2}' | grep -vxE 'lib(c|m|dl|rt|pthread|gcc_s)\.so\.[0-9]+|ld-linux-x86-64\.so\.2' || true)
  [ -z "$others" ] || stop "$program needs libraries that may be missing on another computer: $others"
  # A plain `cargo build` leaves the paths of the sources of the dependencies in a program, and
  # with them the name of whoever built it.
  for trace in "$HOME/" "$root/" /.cargo/registry/ /.rustup/toolchains/; do
    if grep -aqF -- "$trace" "$file"; then stop "$program holds the path $trace of the computer it was built on; see docs/building.md"; fi
  done
done
# A window that takes releases from this computer names the variable for that.
if grep -aqF EASYLABS_LOCAL_RELEASES "$from/easylabs-gui"; then
  [ -n "$trial" ] || stop 'easylabs-gui is built to try out an update and would take releases from anybody; build it again without --for-trial'
else
  [ -z "$trial" ] || stop 'easylabs-gui takes releases from the page of the project only; build it with linux-programs.sh --for-trial'
fi
# Each of them: a program that an earlier build left there would go in with the new ones, and an
# update asks every program before it uses a package. The older version of older-version.sh gets
# the worker of the newer one, which only another system can build.
for program in easylabs-gui easylabs easylabs-worker; do
  [ -z "$trial" ] || [ "$program" != easylabs-worker ] || continue
  told=$("$from/$program" --version) || stop "$program does not say its version; build again"
  [ "$told" = "$program $version" ] || stop "$program says \"$told\", Cargo.toml says $version; build again"
done
bundle=$root/target/licence-bundle/THIRD-PARTY-LICENSES.txt
[ -f "$bundle" ] || stop 'the licence bundle is missing (docs/building.md, "The licence bundle")'
[ ! "$bundle" -ot "$root/Cargo.lock" ] || stop 'the licence bundle is older than Cargo.lock; make it again'
grep -q 'programs for Linux' <(head -n 9 "$bundle") || stop 'the licence bundle is not the one for Linux; make it with --for linux'
(cd "$root/assets/fonts" && sha256sum --check --strict --quiet SHA256SUMS) || stop 'a font is not the one of assets/fonts/SHA256SUMS'

# --- The folder ------------------------------------------------------------------------------
mkdir -p "$folder/assets" "$folder/remote/linux-x86_64"
install -m 755 "$from/easylabs-gui" "$from/easylabs" "$from/easylabs-worker" "$folder"
# The worker here is the one for other machines, too. It lies there once more and not as a link:
# an update takes no links from a package.
install -m 755 "$from/easylabs-worker" "$folder/remote/linux-x86_64"
install -m 644 "$root/LICENSE" "$bundle" "$folder"
cp -R "$root/assets/fonts" "$folder/assets/fonts"
sed "s/{version}/$version/g" "$root/tools/package/README-linux.txt" > "$folder/README.txt"
# Only the programs can be started, whatever the rights in the source tree say.
find "$folder" -type d -exec chmod 755 {} +
find "$folder" -type f ! -name 'easylabs*' -exec chmod 644 {} +

# --- The list of its files --------------------------------------------------------------------
list=$(bash "$root/tools/package/file-list.sh" "$folder" "$version" linux-x86_64)
printf '%s\n' "$list" > "$folder/easylabs-files.json"
chmod 644 "$folder/easylabs-files.json"

# --- The tar.gz file -------------------------------------------------------------------------
# The folder in it is called EasyLabs in every version: whoever unpacks a newer one over it keeps
# what leads to the programs. Neither the user nor the time of this computer goes in: the same
# files give the same archive.
#
# An update reads it from the front to the back and knows every file by the list, which comes
# first. It takes plain files and folders with names of up to 100 bytes and nothing else
# (crates/easylabs-update/src/tar.rs): tar writes a longer name into an entry of its own.
long=$(cd "$folder" && find . -mindepth 1 -printf 'EasyLabs/%P/\n' | grep -E '^.{101}' || true)
[ -z "$long" ] || stop "an update takes no name of more than 100 bytes: $long"
when=${SOURCE_DATE_EPOCH:-$(git -C "$root" log -1 --format=%ct 2> /dev/null || date +%s)}
{ cd "$folder"; printf '.\n./easylabs-files.json\n'; find . -mindepth 1 ! -path ./easylabs-files.json | sort; } |
  tar --create --directory "$folder" --no-recursion --files-from=- --format=gnu --mtime="@$when" \
    --owner=0 --group=0 --numeric-owner --transform 's,^\.,EasyLabs,' | gzip -9 --no-name > "$archive"
(cd "$out" && sha256sum --binary "$name.tar.gz" > "$name.tar.gz.sha256")

(cd "$folder" && find . -type f -printf '%12s  %P\n' | sort -k 2)
echo "$archive"
echo "SHA-256 $(cut -d ' ' -f 1 "$archive.sha256")"
