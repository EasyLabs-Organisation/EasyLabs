#!/usr/bin/env bash
# Walks through an update with two whole packages and nobody at the computer: the window of the
# older version finds the newer one, loads it and puts it in its own place. It presses the buttons
# for that by itself, as a screen reader would. Runs on Linux and on a Mac, needs no network and no
# rights of an administrator, touches no settings and deletes what it made. It is what
# try-update.ps1 is for Windows, where a person presses the buttons.
#
#   bash tools/package/try-update.sh [--cut] <folder of older-version.sh> [<picture>]
#
# On Linux there has to be a screen, DISPLAY or WAYLAND_DISPLAY. With a second argument it writes
# what the screen shows in the end to that file, a PNG file: under X11 with `import` of ImageMagick,
# under Wayland not at all, and on a Mac only if the terminal may record the screen.
#
#   --cut  ends EasyLabs in the middle of the exchange, as when the power goes, and opens it
#          again: the older version has to be back, whole, and say what happened.
#
# Exit codes: 0 everything works, 1 something does not.
set -euo pipefail
export LC_ALL=C
stop() { echo "try-update.sh: $1" >&2; exit 1; }
cut=''
if [ "${1:-}" = --cut ]; then cut=yes; shift; fi
[ $# -ge 1 ] && [ -d "$1" ] || stop 'the folder of older-version.sh is missing'
given=$(cd "$1" && pwd)
picture=''
if [ $# -ge 2 ]; then picture=$(cd "$(dirname "$2")" && pwd)/$(basename "$2"); fi
# What a person has after unpacking, what an update keeps for itself beside or in it, and where the
# programs lie in it.
if [ "$(uname -s)" = Darwin ]; then
  mac=yes
  end=macos-arm64.dmg
  what=EasyLabs.app
  own=.EasyLabs.app-update
  programs=Contents/MacOS/
else
  mac=''
  end=linux-x86_64.tar.gz
  what=EasyLabs
  own=EasyLabs/easylabs-update
  programs=''
fi
older=$(echo "$given"/EasyLabs-*-"$end")
newer=$(echo "$given"/release/EasyLabs-*-"$end")
for file in "$older" "$newer" "$newer.signed" "$given/release/releases.json" "$given/public-key" "$given/local-releases"; do
  [ -f "$file" ] || stop "$file is missing; older-version.sh makes it"
done
version_of() { local name=${1##*/EasyLabs-}; echo "${name%-"$end"}"; }
old=$(version_of "$older")
new=$(version_of "$newer")

# Spaces and a letter outside ASCII in the path, as in many home folders.
place=$(mktemp -d "${TMPDIR:-/tmp}/EasyLabs update "$'\xc3\xa9'" XXXXXXXX")
# The path as the system writes it: a Mac reaches the folder for temporary files through a link.
place=$(cd "$place" && pwd -P)
folder=$place/here/$what
own=$place/here/$own
window=$folder/${programs}easylabs-gui
easylabs=$folder/${programs}easylabs
said=$place/window.txt
told=$place/told.txt
server=''
first=''

# --- What the walk asks the system for -------------------------------------------------------
# The windows of this walk: programs of its own folder, and nobody else's.
windows() {
  local one
  if [ -n "$mac" ]; then
    # The system may write the letter outside ASCII in another way, so only the end of the path counts.
    pgrep -f "${place##* }/here/.*/easylabs-gui" || true
    return
  fi
  for one in /proc/[0-9]*; do
    case $(readlink "$one/exe" 2> /dev/null) in "$place/here/"*easylabs-gui*) echo "${one#/proc/}" ;; esac
  done
}
clean() {
  local one
  for one in $(windows); do kill -KILL "$one" 2> /dev/null || true; done
  if [ -n "$server" ]; then kill "$server" 2> /dev/null || true; fi
  if [ -n "$mac" ]; then
    for one in "$place/volume" "$own/image"; do
      if [ -d "$one" ]; then hdiutil detach -quiet -force "$one" 2> /dev/null || true; fi
    done
  fi
  rm -rf -- "$place" || true
}
trap clean EXIT
# Unpacks the package $1 into the new folder $2, as a person does it.
unpack() {
  mkdir "$2"
  if [ -z "$mac" ]; then tar --extract --gzip --file "$1" --directory "$2"; return; fi
  mkdir "$place/volume"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$place/volume" "$1"
  ditto "$place/volume/EasyLabs.app" "$2/EasyLabs.app"
  hdiutil detach -quiet "$place/volume" || hdiutil detach -quiet -force "$place/volume"
  rmdir "$place/volume"
}
if command -v sha256sum > /dev/null; then checksum() { sha256sum; }; else checksum() { shasum -a 256; }; fi
# What lies in the folder $1: every file with its checksum and whether it can be started, but
# nothing of what an update keeps for itself.
contents() {
  (
    cd "$1"
    find . ! -type d ! -path './easylabs-update/*' | sort | while IFS= read -r file; do
      if [ -L "$file" ]; then kind=link; elif [ -x "$file" ]; then kind=program; else kind=file; fi
      echo "$kind $(checksum < "$file" | cut -d ' ' -f 1) $file"
    done
  )
}
# Tries the command after $1 until it succeeds, for $1 seconds at the most, and says whether it did.
within() {
  local last=$((SECONDS + $1))
  shift
  until "$@"; do
    [ "$SECONDS" -lt "$last" ] || return 1
    sleep 0.2
  done
}
gone() { ! kill -0 "$1" 2> /dev/null; }
opened() { [ -n "$(windows)" ]; }
closed() { [ -z "$(windows)" ]; }
# The window tells that an update failed, whatever the reason.
has_failed() { grep -q '^the window says: ' "$told" 2> /dev/null; }
is_through() { gone "$first" || has_failed; }
is_over() { opened && [ ! -e "$own/journal.json" ] && [ ! -e "$own/back.json" ]; }
# Writes what the screen shows to the picture.
look() {
  if [ -z "$picture" ]; then return; fi
  if [ -n "$mac" ]; then screencapture -x "$picture"; elif [ -z "${WAYLAND_DISPLAY:-}" ]; then import -window root "$picture"; fi
}
# Ends the walk with everything that helps to see why.
failed() {
  {
    for file in "$told" "$said" "$place/server.txt" "$own/journal.json"; do
      if [ -s "$file" ]; then echo "--- ${file##*/}"; tail -n 60 "$file"; fi
    done
    echo '--- the windows'; windows
    echo '--- the files'; (cd "$place/here" && find . -maxdepth 4 | sort | head -n 80)
    look
  } >&2 || true
  stop "$1"
}
# Opens the program as a double click does.
start() {
  rm -f -- "$told"
  : > "$said"
  if [ -n "$mac" ]; then
    open -n --env "HOME=$HOME" --env "EASYLABS_LOCAL_RELEASES=$EASYLABS_LOCAL_RELEASES" --stdout "$said" --stderr "$said" "$folder"
  else
    "$window" > "$said" 2>&1 &
    first=$!
  fi
  within 60 opened || failed 'no window came up'
  if [ -n "$mac" ]; then first=$(windows); first=${first%%$'\n'*}; fi
}
# Asks the windows to end: on a Mac as Cmd+Q does it.
quit() {
  local one
  for one in $(windows); do
    if [ -z "$mac" ]; then kill "$one" 2> /dev/null || true; continue; fi
    osascript -l JavaScript - "$one" << 'END' > /dev/null
ObjC.import('AppKit')
function run(argv) { $.NSRunningApplication.runningApplicationWithProcessIdentifier(Number(argv[0])).terminate }
END
  done
}

# --- The two versions, and the newer one as a release of this computer -------------------------
unpack "$older" "$place/here"
unpack "$older" "$place/older"
unpack "$newer" "$place/newer"
# A copy: whoever fetched the folder from another computer may have lost the right to start it.
cp "$given/local-releases" "$place/local-releases"
chmod 700 "$place/local-releases"
"$place/local-releases" "$given/release" > "$place/port" 2> "$place/server.txt" &
server=$!
within 10 test -s "$place/port" || stop "the server does not run: $(cat "$place/server.txt")"
# A home of its own: nothing of the person who runs this is read or changed.
export HOME=$place/home
unset XDG_DATA_HOME XDG_CONFIG_HOME XDG_CACHE_HOME EASYLABS_HOME
mkdir "$HOME"
# The port, the key that counts, and where the window tells what it does by itself.
EASYLABS_LOCAL_RELEASES="$(cat "$place/port") $(cat "$given/public-key") $told"
export EASYLABS_LOCAL_RELEASES

# --- The walk ----------------------------------------------------------------------------------
echo "EasyLabs $old opens, as on its first day, and goes to $new by itself."
start
if [ -z "$cut" ]; then
  is=newer
  version=$new
  within 300 is_through || failed 'EasyLabs did not get through the update'
  if has_failed; then failed 'the update failed'; fi
  cat "$told"
  # The new window opened before the old program ended, or the old one opened again.
  within 60 is_over || failed 'no window opened again, or the exchange did not come to its end'
else
  is=older
  version=$old
  # The journal is there from the first step of the exchange on until the new window is open.
  last=$((SECONDS + 300))
  until [ -e "$own/journal.json" ]; do
    if is_through; then failed 'the update ended before its files were exchanged'; fi
    [ "$SECONDS" -lt "$last" ] || failed 'EasyLabs did not get to the exchange'
    sleep 0.01
  done
  kill -KILL "$first" 2> /dev/null || true
  for one in $(windows); do kill -KILL "$one" 2> /dev/null || true; done
  # Otherwise the shell says that one of its programs was killed, as if that were an error.
  wait "$first" 2> /dev/null || true
  within 10 closed || failed 'EasyLabs could not be ended'
  [ -e "$own/journal.json" ] && [ ! -e "$own/opened" ] || failed 'the exchange was over before it could be cut short; start this script again'
  cat "$told"
  echo 'EasyLabs was ended in the middle of the exchange. It opens again.'
  start
  within 120 is_over || failed 'EasyLabs did not bring its files in order'
  within 60 has_failed || failed 'the window does not say that the update was cut short'
  grep -qF "The update failed. You still have $old." "$told" || failed "the window does not say that you still have $old"
fi
# Time to draw itself.
sleep 5
opened || failed 'the window closed again'
look
quit
within 20 closed || failed 'the window does not close when it is asked to'

# --- What is there now -------------------------------------------------------------------------
differs=$(diff <(contents "$place/$is/$what") <(contents "$folder")) || failed "this is not EasyLabs $version, whole:
$differs"
if [ -n "$mac" ]; then codesign --verify --deep --strict "$folder" || failed 'the signature does not fit the program: macOS would call it damaged'; fi
says=$("$easylabs" --version)
[ "$says" = "easylabs $version" ] || failed "the command line says \"$says\""
project="$place/My first model"
"$easylabs" new --folder "$project" > /dev/null || failed "easylabs new ended with $?"
# Every command first removes what an update has left.
is_tidy() {
  "$easylabs" check --project "$project" > /dev/null || return 1
  if [ -n "$mac" ]; then [ ! -e "$own" ]; else [ -z "$(ls -A "$own" | grep -vx use.lock)" ]; fi
}
within 30 is_tidy || failed 'something of the update is left'
if [ -n "$cut" ]; then
  echo "The older version is back, whole, after an update that was cut short."
else
  echo "The update works: $old became $new, file by file."
fi
