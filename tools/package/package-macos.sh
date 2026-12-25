#!/usr/bin/env bash
# Puts a release build of EasyLabs for macOS (Apple chips) together for people who do not build it
# themselves: the program EasyLabs.app with everything that belongs to it and a list of its files, a
# disk image (.dmg) with it and the checksum of the image. Builds nothing, needs no network and
# replaces nothing. It is what package.ps1 is for Windows and package.sh for Linux.
#
#   bash tools/package/package-macos.sh [--for-trial] <folder with the programs> <worker for Linux> [<folder for the result>]
#
# Needed before, as docs/building.md describes: the three programs from macos-programs.sh in one
# folder, easylabs-worker from linux-worker.sh for runs on another machine, and the licence bundle
# for macOS. The result goes to target/package by default; the folder and the image of this version
# must not be there yet. Runs on a Mac: everything it calls comes with macOS and with the command
# line tools of Xcode.
#
#   --for-trial  a package to walk through an update with (try-update.sh): its window takes
#                releases from this computer. It goes to target/package-trial and to nobody else.
#
# The signature is made here and names nobody. Without one, an Apple chip would not start the
# programs, and macOS would call EasyLabs damaged; with this one it asks the person once.
#
# Exit codes: 0 done, 1 something is missing or does not fit.
set -euo pipefail
export LC_ALL=C
stop() { echo "package-macos.sh: $1" >&2; exit 1; }
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
tools=$root/tools/package
trial=''
if [ "${1:-}" = --for-trial ]; then trial=-trial; shift; fi
[ $# -ge 2 ] && [ -d "$1" ] || stop 'the folder with the programs is missing'
from=$(cd "$1" && pwd)
linux_worker=$2
out=${3:-$root/target/package$trial}
version=$(sed -n '/^\[workspace\.package\]/,/^$/s/^version = "\([0-9A-Za-z.+-]*\)"$/\1/p' "$root/Cargo.toml")
[ -n "$version" ] || stop 'Cargo.toml names no version'
name=EasyLabs-$version-macos-arm64
folder=$out/$name
image=$folder.dmg
for made in "$folder" "$image"; do
  [ ! -e "$made" ] || stop "$made is there already; move it away first"
done

# --- What goes in, checked before anything is written ----------------------------------------
oldest=$(plutil -extract LSMinimumSystemVersion raw -o - "$tools/Info.plist")
for program in easylabs-gui easylabs easylabs-worker; do
  file=$from/$program
  [ -f "$file" ] || stop "$program is missing in $from"
  [ "$(lipo -archs "$file" 2> /dev/null || true)" = arm64 ] || stop "$program is no program for macOS on Apple chips"
  # The oldest system a program was built for, as the linker wrote it down.
  built_for=$(otool -l "$file" | awk '$1 == "minos" && !found {print $2; found = 1}')
  [ "$built_for" = "$oldest" ] || stop "$program is built for macOS ${built_for:-that it does not name}, Info.plist says $oldest; see macos-programs.sh"
  # Only what comes with every macOS.
  others=$(otool -L "$file" | awk 'NR > 1 {print $1}' | grep -vE '^(/usr/lib|/System/Library)/' || true)
  [ -z "$others" ] || stop "$program needs libraries that are missing on another Mac: $others"
  # A plain `cargo build` leaves the paths of the sources of the dependencies in a program, and
  # with them the name of whoever built it.
  for trace in "$HOME/" "$root/" /.cargo/registry/ /.rustup/toolchains/; do
    if grep -aqF -- "$trace" "$file"; then stop "$program holds the path $trace of the computer it was built on; see macos-programs.sh"; fi
  done
done
# A window that takes releases from this computer names the variable for that.
if grep -aqF EASYLABS_LOCAL_RELEASES "$from/easylabs-gui"; then
  [ -n "$trial" ] || stop 'easylabs-gui is built to try out an update and would take releases from anybody; build it again without --for-trial'
else
  [ -z "$trial" ] || stop 'easylabs-gui takes releases from the page of the project only; build it with macos-programs.sh --for-trial'
fi
# Each of them: a program that an earlier build left there would go in with the new ones, and an
# update asks every program before it uses a package.
for program in easylabs-gui easylabs easylabs-worker; do
  told=$("$from/$program" --version) || stop "$program does not say its version; build again"
  [ "$told" = "$program $version" ] || stop "$program says \"$told\", Cargo.toml says $version; build again"
done
# An ELF file for x86_64: its magic number, 64 bits, little endian, and machine 0x3E.
[ -f "$linux_worker" ] || stop "there is no worker for Linux at $linux_worker"
start=$(od -An -v -tx1 -N20 "$linux_worker" | tr -d ' \n')
[ "${start:0:12} ${start:36:4}" = '7f454c460201 3e00' ] || stop "$linux_worker is no program for Linux on x86_64"
bundle=$root/target/licence-bundle/THIRD-PARTY-LICENSES.txt
[ -f "$bundle" ] || stop 'the licence bundle is missing (docs/building.md, "The licence bundle")'
[ ! "$bundle" -ot "$root/Cargo.lock" ] || stop 'the licence bundle is older than Cargo.lock; make it again'
grep -q 'programs for macOS' <(head -n 9 "$bundle") || stop 'the licence bundle is not the one for macOS; make it with --for macos'
(cd "$root/assets/fonts" && shasum -a 256 --check --quiet SHA256SUMS) || stop 'a font is not the one of assets/fonts/SHA256SUMS'

# --- The program -----------------------------------------------------------------------------
# A signed program may hold programs in Contents/MacOS and everything else only in
# Contents/Resources. EasyLabs looks for its files there (`own_files` of easylabs-core).
inside=$folder/EasyLabs.app/Contents
files=$inside/Resources
mkdir -p "$inside/MacOS" "$files/assets" "$files/remote/linux-x86_64" "$files/en.lproj" "$files/de.lproj"
install -m 755 "$from/easylabs-gui" "$from/easylabs" "$from/easylabs-worker" "$inside/MacOS"
install -m 755 "$linux_worker" "$files/remote/linux-x86_64/easylabs-worker"
install -m 644 "$root/LICENSE" "$bundle" "$files"
cp -R "$root/assets/fonts" "$files/assets/fonts"
sed -e "s/{version}/$version/" -e "s/{numbers}/${version%%-*}/" "$tools/Info.plist" > "$inside/Info.plist"
plutil -lint -s "$inside/Info.plist" || stop 'Info.plist cannot be read'
# The English sentences stand in Info.plist itself; the folder says that the program speaks it.
echo '"CFBundleName" = "EasyLabs";' > "$files/en.lproj/InfoPlist.strings"
install -m 644 "$tools/InfoPlist.de.strings" "$files/de.lproj/InfoPlist.strings"
plutil -lint -s "$files/de.lproj/InfoPlist.strings" || stop 'InfoPlist.de.strings cannot be read'
# The symbol in the sizes of the Finder and the Dock, the second of each pair for fine screens.
symbol=$folder/EasyLabs.iconset
mkdir "$symbol"
for size in 16 32 128; do
  for pair in "$size " "$((2 * size)) @2x"; do
    pixels=${pair%% *}
    sips --resampleHeightWidth "$pixels" "$pixels" "$root/crates/easylabs-gui/symbol/easylabs.png" \
      --out "$symbol/icon_${size}x$size${pair#* }.png" > /dev/null
  done
done
cp "$root/crates/easylabs-gui/symbol/easylabs.png" "$symbol/icon_256x256.png"
iconutil --convert icns --output "$files/EasyLabs.icns" "$symbol"
rm -R "$symbol"
# The mark at its start tells every text program of macOS that it is written in UTF-8.
{ printf '\357\273\277'; sed "s/{version}/$version/g" "$tools/README-macos.txt"; } > "$folder/README.txt"
# Only the programs can be started, whatever the rights in the source tree say.
find "$folder" -type d -exec chmod 755 {} +
find "$folder" -type f ! -name 'easylabs*' -exec chmod 644 {} +

# --- The signature, and the list of the files ------------------------------------------------
# From the inside out: the program as a whole seals what lies in it. Notes the system keeps
# beside a file do not belong into it.
xattr -cr "$folder/EasyLabs.app"
identifier=$(plutil -extract CFBundleIdentifier raw -o - "$inside/Info.plist")
codesign --force --sign - --identifier "$identifier.command-line" "$inside/MacOS/easylabs"
codesign --force --sign - --identifier "$identifier.worker" "$inside/MacOS/easylabs-worker"
# Now every file but the window is as an update will find it. The signature of the whole goes into
# the window and seals the list with the rest: so the list leaves the window out, and what it names
# has to have its own signature before (`System::MACOS` of crates/easylabs-update).
list=$(bash "$tools/file-list.sh" "$folder/EasyLabs.app" "$version" macos-arm64 Contents/MacOS/easylabs-gui)
printf '%s\n' "$list" > "$files/easylabs-files.json"
chmod 644 "$files/easylabs-files.json"
codesign --force --sign - "$folder/EasyLabs.app"
codesign --verify --deep --strict "$folder/EasyLabs.app" || stop 'the signature does not fit the program'

# --- The disk image --------------------------------------------------------------------------
# It opens with the program, the text and a way to the folder for programs. That one belongs only
# into the image: here it would lead out of the folder.
ln -s /Applications "$folder/Applications"
for try in 1 2 3 4 5; do
  # While the system still looks at the new files, making the image can fail with "Resource busy".
  if hdiutil create -volname EasyLabs -fs HFS+ -format ULMO -srcfolder "$folder" "$image" > /dev/null; then break; fi
  rm -f "$image"
  [ "$try" -lt 5 ] || stop 'the disk image could not be made'
  sleep 10
done
rm "$folder/Applications"
hdiutil verify -quiet "$image" || stop 'the disk image is damaged'
(cd "$out" && shasum -a 256 --binary "$name.dmg" > "$name.dmg.sha256")

(cd "$folder" && find . -type f -exec stat -f '%12z  %N' {} + | sort -k 2)
echo "$image"
echo "SHA-256 $(cut -d ' ' -f 1 "$image.sha256")"
