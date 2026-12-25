#!/usr/bin/env bash
# Builds easylabs-worker for Linux (x86_64) on a system so old that the program starts on every
# machine docs/building.md names: AlmaLinux 8 with glibc 2.28, in a container.
#
#   bash tools/package/linux-worker.sh <folder>
#
# The program goes into <folder> as easylabs-worker, for `package.ps1 -LinuxWorker`.
# Needed on this computer: docker, the toolchain of rust-toolchain.toml installed with rustup, and
# the dependencies (`cargo fetch --locked`). Only the container image and its C compiler come from
# the network; the build itself has none. In the container everything lies under neutral paths, so
# the program holds no path of this computer.
set -euo pipefail
stop() { echo "linux-worker.sh: $1" >&2; exit 1; }
mkdir -p "${1:?linux-worker.sh: the folder for the program is missing}"
out=$(cd "$1" && pwd)
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
rustup=$(cd "${RUSTUP_HOME:-$HOME/.rustup}" && pwd -P)
cargo=$(cd "${CARGO_HOME:-$HOME/.cargo}" && pwd -P)
version=$(sed -n 's/^channel = "\([0-9.]*\)".*/\1/p' "$root/rust-toolchain.toml")
bin=toolchains/$version-x86_64-unknown-linux-gnu/bin
[ -x "$rustup/$bin/cargo" ] || stop "the toolchain $version is missing: rustup toolchain install $version"
target=$root/target/linux-worker
mkdir -p "$target"

# AlmaLinux 8, named by its checksum: a tag can point to something else tomorrow. For a newer one,
# `docker pull almalinux:8` says its checksum.
system=almalinux@sha256:768bedc30fe0a536adb0a65d2eddb7caad364e514fbddd0ae9e026975f590342
docker pull --quiet "$system" > /dev/null
echo "Built on $(docker image inspect --format '{{index .RepoDigests 0}}' "$system")"
docker build --quiet --tag easylabs-linux-build - > /dev/null << END
FROM $system
RUN dnf --quiet --assumeyes install gcc
END
# The C compiler of that system is older than the linker Rust prefers on Linux (LLD) and does not
# know it; `-Clinker-features=-lld` takes the linker of the system.
docker run --rm --network none --user "$(id -u):$(id -g)" \
  --volume "$root:/easylabs:ro" --volume "$target:/target" \
  --volume "$rustup:/rustup:ro" --volume "$cargo:/cargo" --workdir /easylabs \
  --env HOME=/tmp --env RUSTUP_HOME=/rustup --env CARGO_HOME=/cargo --env CARGO_TARGET_DIR=/target \
  --env CARGO_BUILD_JOBS="$(nproc)" --env CARGO_TERM_COLOR=never --env "PATH=/rustup/$bin:/usr/bin:/bin" \
  easylabs-linux-build \
  sh -c 'cargo build --locked --offline --release -p easylabs-worker --config "target.x86_64-unknown-linux-gnu.rustflags=[\"-Clinker-features=-lld\"]" &&
    strip -o /target/easylabs-worker /target/release/easylabs-worker'
cp "$target/easylabs-worker" "$out/easylabs-worker"
chmod 755 "$out/easylabs-worker"

# --- Is it what it is meant to be? -------------------------------------------------------------
glibc=$(objdump -T "$out/easylabs-worker" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -n 1)
[ "$(printf '%s\nGLIBC_2.28\n' "$glibc" | sort -V | tail -n 1)" = GLIBC_2.28 ] || stop "it needs $glibc, allowed is GLIBC_2.28"
# Only libraries that every such system has.
others=$(objdump -p "$out/easylabs-worker" | awk '$1 == "NEEDED" {print $2}' | grep -vxE 'lib(c|m|dl|rt|pthread|gcc_s)\.so\.[0-9]+|ld-linux-x86-64\.so\.2' || true)
[ -z "$others" ] || stop "it needs libraries that may be missing on another machine: $others"
for trace in "$HOME/" "$root/"; do
  if grep -aqF -- "$trace" "$out/easylabs-worker"; then stop "it holds the path $trace of this computer"; fi
done
# Without its arguments the program refuses, in the words EasyLabs reads: so it starts here, on a
# system without a compiler.
answer=$(docker run --rm --network none --volume "$out:/worker:ro" "$system" /worker/easylabs-worker remote || true)
case $answer in
  '@easylabs/1 error '*) ;;
  *) stop "it does not start on $system: $answer" ;;
esac
echo "easylabs-worker: $(stat -c %s "$out/easylabs-worker") bytes, needs $glibc"
