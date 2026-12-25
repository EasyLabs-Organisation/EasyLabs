#!/usr/bin/env bash
# Tries out a finished package for Linux on fresh systems: each one a new container with what a
# desktop of that system has, in it a user without the rights of an administrator and without a
# network, and try-package.sh, first with a window under X11, then with one under Wayland.
#
#   bash tools/package/try-on-systems.sh <tar.gz file> <folder for the pictures> [<system>...]
#   bash tools/package/try-on-systems.sh --update <folder> <folder for the pictures> [<system>...]
#
# Without names it takes the four systems below. A container has no graphics card: Mesa draws in
# software. Needs docker, and the network for the images and their packages.
#
#   --update  walks through an update instead (try-update.sh), once whole and once cut short. The
#             folder is the one older-version.sh made.
#
# Exit codes: 0 it works on all of them, 1 it does not on at least one.
set -euo pipefail
stop() { echo "try-on-systems.sh: $1" >&2; exit 1; }
update=''
if [ "${1:-}" = --update ]; then update=yes; shift; fi
[ $# -ge 2 ] || stop 'what to try out or the folder for the pictures is missing'
given=$(realpath -e -- "$1") || stop "there is no $1"
mkdir -p "$2"
pictures=$(realpath -e -- "$2")
shift 2
[ $# -gt 0 ] || set -- ubuntu:22.04 ubuntu:24.04 debian:12 fedora:latest
tools=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

# What draws the window and what every desktop has beside it; then a screen without a device, for
# X11 and for Wayland, and what looks at it. OpenSSL is not named: the programs bring their own.
debian=(libegl1 libgl1-mesa-dri libvulkan1 mesa-vulkan-drivers
  libx11-6 libx11-xcb1 libxcb1 libxcursor1 libxi6 libxrandr2 libxkbcommon0 libxkbcommon-x11-0
  libwayland-client0 libwayland-cursor0 libwayland-egl1
  xvfb xauth x11-utils imagemagick weston)
fedora=(mesa-libEGL mesa-dri-drivers vulkan-loader mesa-vulkan-drivers
  libX11 libX11-xcb libxcb libXcursor libXi libXrandr libxkbcommon libxkbcommon-x11
  libwayland-client libwayland-cursor libwayland-egl
  xorg-x11-server-Xvfb xorg-x11-xauth xwininfo ImageMagick weston tar gzip findutils diffutils)

# In the container: $1 is the package or the folder with the two versions, $2 the picture.
if [ -n "$update" ]; then
  try='bash /tools/try-update.sh "$1" "$2" && bash /tools/try-update.sh --cut "$1"'
  minutes=20
else
  try='bash /tools/try-package.sh "$1" "$2"'
  minutes=10
fi
under_x11="xvfb-run --auto-servernum --server-args='-screen 0 1280x800x24' bash -c '$try' - \"\$1\" \"\$2\""
under_wayland='mkdir -m 700 "$XDG_RUNTIME_DIR"
backend=headless
if weston --help | grep -c headless-backend.so > /dev/null; then backend=headless-backend.so; fi
weston --backend="$backend" --socket=easylabs --idle-time=0 > /tmp/weston.txt 2>&1 &
for second in $(seq 30); do if [ -e "$XDG_RUNTIME_DIR/easylabs" ]; then break; fi; sleep 1; done
[ -e "$XDG_RUNTIME_DIR/easylabs" ] || { cat /tmp/weston.txt; exit 1; }
export WAYLAND_DISPLAY=easylabs
'$try

wrong=()
for system in "$@"; do
  case $system in
    fedora:*) install="dnf --quiet --assumeyes install ${fedora[*]}" ;;
    *) install="apt-get update -q -o Acquire::Retries=3 && apt-get install -y -q --no-install-recommends -o Acquire::Retries=3 ${debian[*]}" ;;
  esac
  docker pull --quiet "$system" > /dev/null
  echo "=== $(docker image inspect --format '{{index .RepoDigests 0}}' "$system") ($system)"
  docker build --quiet --tag easylabs-try-package - > /dev/null << END
FROM $system
RUN $install
RUN mkdir -p -m 1777 /tmp/.X11-unix
END
  picture=${system//[:.\/]/-}${update:+-update}.png
  for screen in X11 Wayland; do
    echo "--- $system, $screen"
    if [ "$screen" = X11 ]; then command=$under_x11; else command=$under_wayland; fi
    # --init: xvfb-run waits for a signal of the screen it starts, and that never sends one to the
    # first process of a container. Whatever else hangs is given up after some minutes; that ends
    # only the command, so the container is taken away by its name.
    timeout "${minutes}m" docker run --rm --init --name easylabs-try-package --network none --user "$(id -u):$(id -g)" \
      --volume "$(dirname "$given"):/package:ro" --volume "$tools:/tools:ro" --volume "$pictures:/pictures" \
      --env LANG=C.UTF-8 --env XDG_RUNTIME_DIR=/tmp/runtime \
      easylabs-try-package bash -c "$command" - "/package/$(basename "$given")" "/pictures/$picture" ||
      { echo "It ended with $?."; wrong+=("$system ($screen)"); }
    docker rm --force easylabs-try-package > /dev/null 2>&1 || true
  done
done
[ ${#wrong[@]} = 0 ] || stop "it does not work on: ${wrong[*]}"
if [ -n "$update" ]; then echo 'The update works on all of them.'; else echo 'The package works on all of them.'; fi
