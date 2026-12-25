#!/usr/bin/env bash
# Builds the three programs of EasyLabs for macOS, on a Mac with an Apple chip. They start from the
# system on that Info.plist names, and they hold no path of this computer.
#
#   bash tools/package/macos-programs.sh [--for-trial] <folder>
#
# The programs go into <folder> as easylabs-gui, easylabs and easylabs-worker, ready for
# package-macos.sh. Needed on this computer: the command line tools of Xcode
# (`xcode-select --install`), the toolchain of rust-toolchain.toml installed with rustup, and the
# dependencies (`cargo fetch --locked`). It needs no network.
#
#   --for-trial  programs to walk through an update with (try-update.sh): the window takes releases
#                from this computer, so package-macos.sh packs it only with --for-trial, too. The
#                server for these releases, local-releases, lies beside them then.
set -euo pipefail
stop() { echo "macos-programs.sh: $1" >&2; exit 1; }
[ "$(uname -sm)" = 'Darwin arm64' ] || stop 'this computer is no Mac with an Apple chip'
what=(-p easylabs-gui -p easylabs-cli -p easylabs-worker)
trial=''
if [ "${1:-}" = --for-trial ]; then
  trial=yes
  # One crate alone gets the assertions of a debug build: without them it refuses this feature. All
  # others are those of a release.
  what+=(--features easylabs-gui/local-releases-for-tests
    --config profile.release.package.easylabs-components.debug-assertions=true)
  shift
fi
mkdir -p "${1:?macos-programs.sh: the folder for the programs is missing}"
out=$(cd "$1" && pwd)
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
rustup=$(cd "${RUSTUP_HOME:-$HOME/.rustup}" && pwd -P)
cargo=$(cd "${CARGO_HOME:-$HOME/.cargo}" && pwd -P)
target=${CARGO_TARGET_DIR:-$root/target}

# A program holds the paths of its sources, for example in the messages of its errors, and with
# them the name of whoever built it. They get the names that tools/cap/cargo.ps1 gives them on
# Windows.
flags=''
for path in "$root=/easylabs" "$cargo=/cargo" "$rustup=/rustup"; do
  case $path in *[\"\'\\]*) stop "a path holds a character that cannot be passed on: $path" ;; esac
  flags="$flags${flags:+,}\"--remap-path-prefix=$path\""
done
# The compiler and the linker read the oldest system from here.
MACOSX_DEPLOYMENT_TARGET=$(plutil -extract LSMinimumSystemVersion raw -o - "$root/tools/package/Info.plist")
export MACOSX_DEPLOYMENT_TARGET
cd "$root"
cargo build --locked --offline --release --config "target.aarch64-apple-darwin.rustflags=[$flags]" "${what[@]}"
for program in easylabs-gui easylabs easylabs-worker; do
  # A new file every time: macOS remembers the signature of a file it has started before.
  rm -f "$out/$program"
  strip -o "$out/$program" "$target/release/$program"
  # An Apple chip starts no program without a signature. This one names nobody.
  codesign --force --sign - "$out/$program"
  chmod 755 "$out/$program"
  echo "$program: $(stat -f %z "$out/$program") bytes"
done
[ -z "$trial" ] || rustc --edition 2024 -O -o "$out/local-releases" crates/easylabs-update/examples/local_releases.rs
