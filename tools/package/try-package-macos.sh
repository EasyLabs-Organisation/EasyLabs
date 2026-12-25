#!/usr/bin/env bash
# Tries out a finished package for macOS the way a person would use it: checks the checksum, opens
# the disk image, copies the program out of it, makes a project and trains it with the programs in
# it. Needs no network and no rights of an administrator, touches no settings and deletes what it
# made. It is what try-package.ps1 is for Windows and try-package.sh for Linux.
#
#   bash tools/package/try-package-macos.sh <dmg file> [<picture>]
#
# With a second argument it also opens the program as a double click does, lets the window draw for
# a while, writes a picture of the screen to that file (a PNG file), and quits it as Cmd+Q does. For
# that the terminal has to be allowed to record the screen: System Settings, "Privacy & Security",
# "Screen Recording".
#
# What it cannot try is the way of a file from the internet: macOS asks a person whether it may
# open that.
#
# Exit codes: 0 everything works, 1 something does not.
set -euo pipefail
export LC_ALL=C
stop() { echo "try-package-macos.sh: $1" >&2; exit 1; }
[ $# -ge 1 ] && [ -f "$1" ] || stop 'the file to try out is missing'
name=$(basename "$1")
image=$(cd "$(dirname "$1")" && pwd)/$name
picture=${2:-}
[[ $name =~ ^EasyLabs-(.+)-macos-arm64\.dmg$ ]] || stop 'the name of the file is not that of a package'
version=${BASH_REMATCH[1]}
(cd "$(dirname "$image")" && shasum -a 256 --check --quiet "$name.sha256") || stop 'the checksum beside the file is another one'

# Spaces and a letter outside ASCII in the path, as in many home folders.
place=$(mktemp -d "${TMPDIR:-/tmp}/EasyLabs package "$'\xc3\xa9'" XXXXXXXX")
# The path as the system writes it: the folder for temporary files is reached through a link.
place=$(cd "$place" && pwd -P)
volume=$place/volume
window=''
clean() {
  if [ -n "$window" ]; then kill "$window" 2> /dev/null || true; fi
  if [ -d "$volume/EasyLabs.app" ]; then hdiutil detach -quiet -force "$volume" || true; fi
  rm -rf -- "$place"
}
trap clean EXIT
mkdir "$volume"
hdiutil attach -quiet -nobrowse -readonly -mountpoint "$volume" "$image" || stop 'the disk image does not open'
[ "$(cd "$volume" && echo *)" = 'Applications EasyLabs.app README.txt' ] || stop "the disk image holds something else: $(cd "$volume" && echo *)"
[ "$(readlink "$volume/Applications")" = /Applications ] || stop 'the disk image does not lead to the folder for programs'
grep -q "EasyLabs $version for macOS" "$volume/README.txt" || stop 'README.txt is not the one of this version'
ditto "$volume/EasyLabs.app" "$place/EasyLabs.app"
hdiutil detach -quiet "$volume" || hdiutil detach -quiet -force "$volume"

app=$place/EasyLabs.app
programs=$app/Contents/MacOS
for program in "$programs/easylabs-gui" "$programs/easylabs" "$programs/easylabs-worker" "$app/Contents/Resources/remote/linux-x86_64/easylabs-worker"; do
  [ -f "$program" ] && [ -x "$program" ] || stop "the package has no program ${program#"$app/"}"
done
for file in EasyLabs.icns LICENSE THIRD-PARTY-LICENSES.txt assets/fonts/SHA256SUMS de.lproj/InfoPlist.strings easylabs-files.json; do
  [ -f "$app/Contents/Resources/$file" ] || stop "$file is missing in the package"
done
codesign --verify --deep --strict "$app" || stop 'the signature does not fit the program: macOS would call it damaged'

# What an update of EasyLabs takes from the program: plain files and folders, and exactly the files
# of its list, beside the list itself and the two files only the signature can vouch for. It gives
# the right to be started to the programs alone, so nothing else may need it.
list=$app/Contents/Resources/easylabs-files.json
grep -qxF "  \"version\": \"$version\"," "$list" || stop 'the list of the files is that of another version'
grep -qxF '  "system": "macos-arm64",' "$list" || stop 'the list of the files is that of another system'
listed=$(sed -nE 's/^    \{ "path": "([^"]+)", "bytes": ([0-9]+), "sha256": "([0-9a-f]{64})" \},?$/\3 *\1/p' "$list")
(cd "$app" && shasum -a 256 --check --quiet <<< "$listed") || stop 'a file is not the one the list names'
wanted=$({ cut -d '*' -f 2 <<< "$listed"; printf 'Contents/%s\n' MacOS/easylabs-gui Resources/easylabs-files.json _CodeSignature/CodeResources; } | sort)
[ "$(cd "$app" && find . ! -type d | sed 's,^\./,,' | sort)" = "$wanted" ] || stop 'the program holds other files than its list and its signature'
[ -z "$(find "$app" ! -type d ! -type f)" ] || stop 'the program holds more than plain files and folders'
started=$(cd "$app/Contents" && find . -type f \( -perm -100 -o -perm -010 -o -perm -001 \) | sed 's,^\./,,' | sort | tr '\n' ' ')
[ "$started" = 'MacOS/easylabs MacOS/easylabs-gui MacOS/easylabs-worker Resources/remote/linux-x86_64/easylabs-worker ' ] || stop "other files than the programs can be started: $started"

says() { plutil -extract "$1" raw -o - "$app/Contents/Info.plist"; }
[ "$(says CFBundleShortVersionString)" = "$version" ] || stop "the program says it is $(says CFBundleShortVersionString)"
[ "$(says CFBundleExecutable)" = easylabs-gui ] || stop 'a double click starts another program than the window'

# A home of its own: nothing of the person who runs this is read or changed.
export HOME=$place/home
unset EASYLABS_HOME
mkdir "$HOME"
project="$place/My first model"
easylabs=$programs/easylabs
for program in easylabs-gui easylabs easylabs-worker; do
  told=$("$programs/$program" --version) || stop "$program does not say its version"
  [ "$told" = "$program $version" ] || stop "$program says \"$told\""
done
for command in 'new --folder' 'check --project' 'run --project' 'runs --project'; do
  echo "> easylabs $command \"My first model\""
  # shellcheck disable=SC2086 # two words
  "$easylabs" $command "$project" || stop "easylabs ${command%% *} ended with $?"
done
runs=$(find "$project/runs" -mindepth 1 -maxdepth 1 -type d -name 'run-*' | wc -l | tr -d ' ')
[ "$runs" = 1 ] || stop "the training left $runs runs in the project, not one"
[ -d "$HOME/Library/Application Support/EasyLabs" ] || stop 'the settings do not lie where programs of a Mac keep them'
echo 'The package works: it made a project and trained it.'
[ -n "$picture" ] || exit 0

# --- The window ------------------------------------------------------------------------------
system="macOS $(sw_vers -productVersion)"
said=$place/window.txt
: > "$said"
open -n --env "HOME=$HOME" --stdout "$said" --stderr "$said" "$app" || stop "the program does not open under $system"
# The number of the largest window of the program on the screen; nothing while there is none.
number_of_window() {
  osascript -l JavaScript - "$window" << 'END'
ObjC.import('CoreGraphics')
function run(argv) {
  // 1: the windows on the screen; 0: beside no particular one.
  const windows = ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo(1, 0))) || []
  const size = (one) => one.kCGWindowBounds.Width * one.kCGWindowBounds.Height
  const own = windows.filter((one) => String(one.kCGWindowOwnerPID) === argv[0] && one.kCGWindowLayer === 0)
  own.sort((one, other) => size(other) - size(one))
  return own.length && size(own[0]) >= 480 * 360 ? String(own[0].kCGWindowNumber) : ''
}
END
}
failed() { tail -n 40 "$said" >&2 || true; stop "$1"; }
runs_still() { kill -0 "$window" 2> /dev/null; }
number=''
for ((second = 0; second < 60; second++)); do
  # The system may write the letter outside ASCII in another way, so only the end of the path counts.
  [ -n "$window" ] || window=$(pgrep -f "${place##* }/EasyLabs.app/Contents/MacOS/easylabs-gui" || true)
  if [ -n "$window" ]; then
    runs_still || failed "the window closed again under $system"
    number=$(number_of_window)
    [ -z "$number" ] || break
  fi
  sleep 1
done
[ -n "$window" ] || failed "the program did not start under $system"
[ -n "$number" ] || failed "no window came up within a minute under $system"
# Time to load the typefaces and to draw the first start.
sleep 10
runs_still || failed "the window closed after a few seconds under $system"
screencapture -x "$picture" && screencapture -x -o -l "$number" "$place/window.png" ||
  failed 'the screen gives no picture: may the terminal record it?'
# An empty window has one colour, the first start has many. Its middle is looked at, without the
# title bar, which the system draws; in this format every point has the same number of bytes.
sips -s format bmp --cropToHeightWidth 500 1000 "$place/window.png" --out "$place/window.bmp" > /dev/null
colours=$(tail -c +139 "$place/window.bmp" | xxd -p -c 4 | sort -u | wc -l | tr -d ' ')
[ "$colours" -gt 50 ] || failed "the window shows nothing: it has $colours colours"
# As Cmd+Q and "Quit" in the Dock do it. Nothing is unsaved and nothing computes, so it ends
# without a question.
osascript -l JavaScript - "$window" << 'END' > /dev/null
ObjC.import('AppKit')
function run(argv) { $.NSRunningApplication.runningApplicationWithProcessIdentifier(Number(argv[0])).terminate }
END
for ((second = 0; second < 20; second++)); do
  runs_still || break
  sleep 1
done
if runs_still; then failed "the program does not end when it is asked to under $system"; fi
window=''
if grep -q 'without a question' "$said"; then failed 'quitting would not ask about a run that computes'; fi
echo "The window opens under $system, and the program ends when it is asked to."
