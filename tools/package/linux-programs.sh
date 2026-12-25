#!/usr/bin/env bash
# Builds the window and the command line of EasyLabs for Linux (x86_64) on the oldest system the
# package for Linux is for: Ubuntu 22.04 with glibc 2.35, in a container.
#
#   bash tools/package/linux-programs.sh [--for-trial] <folder>
#
# The programs go into <folder> as easylabs-gui and easylabs. With the worker of linux-worker.sh
# beside them, the folder is ready for package.sh.
#
#   --for-trial  programs to walk through an update with (try-update.sh): the window takes releases
#                from this computer, so package.sh packs it only with --for-trial, too. The server
#                for these releases, local-releases, lies beside them then.
#
# Needed on this computer is what linux-worker.sh needs, and from the network comes the same: the
# container image and its packages, nothing for the build itself. In the container everything lies
# under neutral paths, so the programs hold no path of this computer.
set -euo pipefail
stop() { echo "linux-programs.sh: $1" >&2; exit 1; }
programs=(easylabs-gui easylabs)
trial=()
if [ "${1:-}" = --for-trial ]; then
  programs+=(local-releases)
  # One crate alone gets the assertions of a debug build: without them it refuses this feature. All
  # others are those of a release.
  trial=(--features easylabs-gui/local-releases-for-tests
    --config profile.release.package.easylabs-components.debug-assertions=true)
  shift
fi
mkdir -p "${1:?linux-programs.sh: the folder for the programs is missing}"
out=$(cd "$1" && pwd)
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
rustup=$(cd "${RUSTUP_HOME:-$HOME/.rustup}" && pwd -P)
cargo=$(cd "${CARGO_HOME:-$HOME/.cargo}" && pwd -P)
version=$(sed -n 's/^channel = "\([0-9.]*\)".*/\1/p' "$root/rust-toolchain.toml")
bin=toolchains/$version-x86_64-unknown-linux-gnu/bin
[ -x "$rustup/$bin/cargo" ] || stop "the toolchain $version is missing: rustup toolchain install $version"
target=$root/target/linux-programs
mkdir -p "$target"

system=ubuntu:22.04
docker pull --quiet "$system" > /dev/null
echo "Built on $(docker image inspect --format '{{index .RepoDigests 0}}' "$system")"
# The encrypted connections go through OpenSSL, and which version of it a system has differs: the
# newest ones have 4, older ones 3. So the programs bring their own along, the one of Ubuntu 22.04
# with its corrections up to this day. The certificates stay those of the system they run on.
docker build --quiet --tag easylabs-linux-programs - > /dev/null << END
FROM $system
RUN apt-get update -q -o Acquire::Retries=3 && \
  apt-get install -y -q --no-install-recommends -o Acquire::Retries=3 gcc libc6-dev libssl-dev pkg-config
END
docker run --rm --network none --user "$(id -u):$(id -g)" \
  --volume "$root:/easylabs:ro" --volume "$target:/target" \
  --volume "$rustup:/rustup:ro" --volume "$cargo:/cargo" --workdir /easylabs \
  --env HOME=/tmp --env RUSTUP_HOME=/rustup --env CARGO_HOME=/cargo --env CARGO_TARGET_DIR=/target \
  --env CARGO_BUILD_JOBS="$(nproc)" --env CARGO_TERM_COLOR=never --env "PATH=/rustup/$bin:/usr/bin:/bin" \
  --env OPENSSL_STATIC=1 --env OPENSSL_LIB_DIR=/usr/lib/x86_64-linux-gnu --env OPENSSL_INCLUDE_DIR=/usr/include \
  easylabs-linux-programs \
  sh -c 'cargo build --locked --offline --release -p easylabs-gui -p easylabs-cli "$@" &&
    for program in easylabs-gui easylabs; do strip -o "/target/$program" "/target/release/$program" || exit 1; done &&
    if [ $# -gt 0 ]; then rustc --edition 2024 -O -o /target/local-releases crates/easylabs-update/examples/local_releases.rs; fi' \
  - "${trial[@]}"
for program in "${programs[@]}"; do
  cp "$target/$program" "$out/$program"
  chmod 755 "$out/$program"
  echo "$program: $(stat -c %s "$out/$program") bytes"
done
