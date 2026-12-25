#!/usr/bin/env bash
# Tries out a finished package for Linux the way a person would use it: checks the checksum,
# unpacks the file into a new folder, makes a project and trains it with the programs from the
# package. Needs no network and no rights of an administrator, touches no settings and deletes
# what it made. It is what try-package.ps1 is for Windows.
#
#   bash tools/package/try-package.sh <tar.gz file> [<picture>]
#
# With a second argument it also opens the window on the screen of DISPLAY or WAYLAND_DISPLAY,
# lets it draw for a while and closes it. Under X11 it writes what the screen shows then to that
# file (a PNG file; needs `import` of ImageMagick and `xwininfo`).
#
# Exit codes: 0 everything works, 1 something does not.
set -euo pipefail
stop() { echo "try-package.sh: $1" >&2; exit 1; }
[ $# -ge 1 ] || stop 'the file to try out is missing'
archive=$(realpath -e -- "$1") || stop "there is no file $1"
picture=${2:+$(realpath -m -- "$2")}
name=$(basename "$archive")
[[ $name =~ ^EasyLabs-(.+)-linux-x86_64\.tar\.gz$ ]] || stop 'the name of the file is not that of a package'
version=${BASH_REMATCH[1]}
(cd "$(dirname "$archive")" && sha256sum --check --strict --quiet "$name.sha256") || stop 'the checksum beside the file is another one'

# Spaces and a letter outside ASCII in the path, as in many home folders.
place=$(mktemp -d "${TMPDIR:-/tmp}/EasyLabs package "$'\xc3\xa9'" XXXXXXXX")
window=''
clean() {
  if [ -n "$window" ]; then kill "$window" 2> /dev/null || true; fi
  rm -rf -- "$place"
}
trap clean EXIT
tar --extract --gzip --file "$archive" --directory "$place"
[ "$(ls -A "$place")" = EasyLabs ] || stop 'the package holds something beside the folder EasyLabs'
folder=$place/EasyLabs
for program in easylabs-gui easylabs easylabs-worker remote/linux-x86_64/easylabs-worker; do
  [ -f "$folder/$program" ] && [ -x "$folder/$program" ] || stop "the package has no program $program"
done
for file in README.txt LICENSE THIRD-PARTY-LICENSES.txt assets/fonts/SHA256SUMS easylabs-files.json; do
  [ -f "$folder/$file" ] || stop "$file is missing in the package"
done

# What an update of EasyLabs takes from the file: plain files and folders, the list of the files
# in front of them, and exactly the files of that list. It gives the right to be started to the
# programs alone, so nothing else may need it.
kinds=$(tar --list --verbose --gzip --file "$archive" | cut -c 1 | LC_ALL=C sort -u | tr -d '\n')
[ "$kinds" = '-d' ] || stop "the package holds more than plain files and folders ($kinds)"
[ "$(tar --list --gzip --file "$archive" | sed -n 2p)" = EasyLabs/easylabs-files.json ] || stop 'the package does not begin with the list of its files'
grep -qxF "  \"version\": \"$version\"," "$folder/easylabs-files.json" || stop 'the list of the files is that of another version'
grep -qxF '  "system": "linux-x86_64",' "$folder/easylabs-files.json" || stop 'the list of the files is that of another system'
listed=$(sed -nE 's/^    \{ "path": "([^"]+)", "bytes": ([0-9]+), "sha256": "([0-9a-f]{64})" \},?$/\3 *\1/p' "$folder/easylabs-files.json")
(cd "$folder" && sha256sum --check --strict --quiet <<< "$listed") || stop 'a file is not the one the list names'
there=$(cd "$folder" && find . -type f ! -path ./easylabs-files.json -printf '%P\n' | LC_ALL=C sort)
[ "$(cut -d '*' -f 2 <<< "$listed" | LC_ALL=C sort)" = "$there" ] || stop 'the package holds other files than its list'
started=$(cd "$folder" && find . -type f -perm /111 -printf '%P\n' | LC_ALL=C sort | tr '\n' ' ')
[ "$started" = 'easylabs easylabs-gui easylabs-worker remote/linux-x86_64/easylabs-worker ' ] || stop "other files than the programs can be started: $started"

# A home of its own: nothing of the person who runs this is read or changed.
export HOME=$place/home
unset XDG_DATA_HOME XDG_CONFIG_HOME XDG_CACHE_HOME EASYLABS_HOME
mkdir "$HOME"
project="$place/My first model"
easylabs=$folder/easylabs
for program in easylabs-gui easylabs easylabs-worker; do
  told=$("$folder/$program" --version) || stop "$program does not say its version"
  [ "$told" = "$program $version" ] || stop "$program says \"$told\""
done
for command in 'new --folder' 'check --project' 'run --project' 'runs --project'; do
  echo "> easylabs $command \"My first model\""
  # shellcheck disable=SC2086 # two words
  "$easylabs" $command "$project" || stop "easylabs ${command%% *} ended with $?"
done
runs=$(find "$project/runs" -mindepth 1 -maxdepth 1 -type d -name 'run-*' | wc -l)
[ "$runs" = 1 ] || stop "the training left $runs runs in the project, not one"
echo 'The package works: it made a project and trained it.'
[ -n "$picture" ] || exit 0

# --- The window ------------------------------------------------------------------------------
said=$place/window.txt
if [ -n "${WAYLAND_DISPLAY:-}" ]; then
  system=Wayland
  # The library of Wayland writes every message between the window and the desktop.
  WAYLAND_DEBUG=client "$folder/easylabs-gui" > "$said" 2>&1 &
  window=$!
  is_there() { grep -q 'set_title("EasyLabs")' "$said" && grep -q 'set_app_id("easylabs-gui")' "$said" && grep -q '\.attach(wl_buffer' "$said"; }
elif [ -n "${DISPLAY:-}" ]; then
  system=X11
  "$folder/easylabs-gui" > "$said" 2>&1 &
  window=$!
  is_there() { grep -Eq '"EasyLabs": \(("easylabs-gui"|""|\(none\)) "easylabs-gui"\)' <(xwininfo -root -tree); }
else
  stop 'there is no screen: neither WAYLAND_DISPLAY nor DISPLAY is set'
fi
failed() { grep -v '^\[' "$said" | tail -n 40 >&2 || true; window=''; stop "$1"; }
runs_still() { kill -0 "$window" 2> /dev/null; }
for ((second = 0; second < 60; second++)); do
  runs_still || failed "the window closed again under $system"
  if is_there; then break; fi
  sleep 1
done
is_there || failed "no window came up within a minute under $system"
# Time to load the typefaces and to draw the first start.
sleep 10
runs_still || failed "the window closed after a few seconds under $system"
if [ "$system" = X11 ]; then
  import -window root "$picture"
  # An empty window has one colour, the first start has many.
  colours=$(identify -format %k "$picture")
  [ "$colours" -gt 50 ] || failed "the window shows nothing: the screen has $colours colours"
fi
kill "$window"
wait "$window" 2> /dev/null || true
window=''
echo "The window opens under $system."
