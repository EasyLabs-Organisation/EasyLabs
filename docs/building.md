# Building EasyLabs

This page describes the build on Windows (x86_64) with the GNU toolchain, and what differs
[on Linux](#on-linux) and [on macOS](#on-macos). Windows and Linux (Ubuntu 24.04) are tested. On
macOS, EasyLabs has only been built on the computers of GitHub so far.

## What to install

1. **Rust through rustup**, toolchain `1.99.1-x86_64-pc-windows-gnu` (the version is pinned
   in `rust-toolchain.toml`):

   ```
   rustup toolchain install 1.99.1-x86_64-pc-windows-gnu --profile minimal
   ```

   `rust-toolchain.toml` names only the version, so rustup picks the toolchain of your
   default host. If your default host is `x86_64-pc-windows-msvc` (the rustup default on
   Windows), choose the GNU toolchain for this folder once:

   ```
   rustup override set 1.99.1-x86_64-pc-windows-gnu
   ```

   or install rustup with `--default-host x86_64-pc-windows-gnu`. A build with the MSVC
   toolchain has not been tried.

   For `cargo fmt` and `cargo clippy` add the components:
   `rustup component add rustfmt clippy --toolchain 1.99.1-x86_64-pc-windows-gnu`.

2. **`dlltool.exe` on `PATH`.** Some dependencies make the compiler write import libraries
   for Windows libraries, and on the GNU target it does so with `dlltool.exe`.
   - Tested: `llvm-dlltool.exe` of an LLVM build for MinGW-w64 (for example from the MSYS2
     package `mingw-w64-x86_64-llvm`), copied as `dlltool.exe` into a folder of its own
     together with the two libraries it needs, `libgcc_s_seh-1.dll` and
     `libwinpthread-1.dll`.
   - Works as well: `dlltool.exe` of the MinGW-w64 binutils. The computers of GitHub have one and
     build the programs of a release with it. MSYS2 has it in the package
     `mingw-w64-x86_64-binutils`, in the folder `C:\msys64\mingw64\bin`.

   Put the folder on `PATH`, or name it in the environment variable `EASYLABS_TOOLS`:
   `tools\cap\cargo.ps1` puts that folder in front of `PATH` for one build.

Nothing else is needed: the workspace links with the LLD linker and the C runtime that ship
with the Rust toolchain (`.cargo/config.toml`), so no C compiler, Visual Studio or separate
linker has to be installed.

### On Linux

The build needs a C compiler, which links the programs, `pkg-config` and the headers of OpenSSL.
On Ubuntu 24.04:

```
sudo apt-get install build-essential pkg-config libssl-dev
cargo build --locked --release -p easylabs-gui -p easylabs-worker -p easylabs-cli
```

rustup picks the toolchain by itself, and the programs land in `target/release`. The tests that
draw the window need Vulkan; on a computer without a graphics card, the packages `libvulkan1` and
`mesa-vulkan-drivers` draw in software. Beside these tests, the finished package is tried with a
window in containers of four systems, but not on a real desktop yet. Tell us how it goes on yours.
Where the window asks for a folder or a file, it shows the dialog of the desktop, through its portal
(`xdg-desktop-portal`) or `zenity`; where there is neither, a field for the path.

### On macOS

You need a Mac with an Apple chip and the command line tools of Xcode, which link the programs:

```
xcode-select --install
cargo build --locked --release -p easylabs-gui -p easylabs-worker -p easylabs-cli
```

rustup picks the toolchain by itself, and the programs land in `target/release`. The tests compare no
pictures there, because macOS cannot draw in software. So far nobody has built EasyLabs on a Mac of
their own, only the computers of GitHub have. Tell us how it goes on yours. A Mac with an Intel
processor has not been tried.

## Build and test

Run everything here in the folder of the source, the one with `Cargo.toml`. You get it with
`git clone https://github.com/EasyLabs-Organisation/EasyLabs.git`, or with **Code** and then **Download ZIP** on
the page of the project.

```
cargo fetch --locked
cargo build --locked --offline --workspace
cargo test --locked --offline --workspace
```

`cargo fetch --locked` downloads the dependencies named in `Cargo.lock` into the cargo cache;
it is the only step that needs the network. All later steps work with `--offline`.
Dependencies are exact pins (`=x.y.z`) and the lock file is committed, so `--locked` must
always succeed; if it does not, the lock file and the manifests disagree.

The last line runs the tests of the whole workspace. That takes an hour or more, and all their
programs together about 90 GB of disk space. `cargo test --locked --offline -p <crate>` tests one
crate, and `.github/scripts/test-in-parts.ps1` (for PowerShell 7.4 or newer) runs all of them in
parts that it deletes again.

Before you send a change, run these checks:

```
cargo fmt --all --check
cargo clippy --locked --offline --workspace --all-targets -- -D warnings
```

On Windows, `cargo fmt --all --check` can fail with "os error 206" (the command line it
builds for rustfmt is longer than Windows allows). Check the crates one by one instead, for
example `cargo fmt --check -p easylabs-gui`, or run it on Linux.

`.cargo/config.toml` limits a build to six parallel compiler processes. Use `-j <N>` to
change that for one build. Do not set `RUSTFLAGS`: on the GNU target it would replace the
linker settings of `.cargo/config.toml`. Pass extra compiler flags with
`--config "target.x86_64-pc-windows-gnu.rustflags=[...]"`, which cargo merges with them.

## Optional: the build scripts

`tools\cap\cargo.ps1` runs cargo with the pinned GNU toolchain, offline unless
`EASYLABS_FETCH=1` is set, and with `EASYLABS_TOOLS` in front of `PATH`:

```
powershell -NoProfile -ExecutionPolicy Bypass -File tools\cap\cargo.ps1 "test --locked --offline --workspace"
```

A second argument names a separate target folder under `target\`, a third another
toolchain.

### A resource cap for the build

A full build compiles large dependencies and can take a lot of memory. `tools\cap\capped.ps1`
runs `cargo.ps1` under EasyLabs' own resource cap, the program `easylabs-cap` of the crate
`easylabs-caps`: a bound on the committed memory of cargo and everything it starts, and on
its share of processor time. A build that needs more memory than allowed then fails with an
out-of-memory error instead of slowing the whole computer down.

```
powershell -NoProfile -ExecutionPolicy Bypass -File tools\cap\capped.ps1 -MemoryMiB 16384 -CpuPercent 50 "build --locked --offline --workspace"
```

The first call builds `easylabs-cap` itself into `target\cap-tool` (a small crate, built
without a cap). The cap is optional; a plain `cargo build` works without it.

### Optional: a compiler cache

A compiler cache such as `sccache` can be used in the usual way
(`RUSTC_WRAPPER=sccache` or `build.rustc-wrapper` in your own cargo configuration). It is not
needed and not configured by the project.

## Release builds and local paths

```
cargo build --locked --offline --release -p easylabs-cli -p easylabs-worker -p easylabs-gui
```

The programs land in `target\release`: `easylabs.exe` (command line), `easylabs-worker.exe`
(the worker the command line starts; keep it next to `easylabs.exe`) and `easylabs-gui.exe`.

Runs on another machine need the worker built for Linux (x86_64) as well, in the file
`remote/linux-x86_64/easylabs-worker` beside the programs. Build it on Linux with
`bash tools/package/linux-worker.sh <folder>`, which needs docker. EasyLabs never downloads the
worker; without it, such a run is refused before anything is sent. For a try, the environment
variable `EASYLABS_MACHINE_WORKER` can name another file.

A program for Linux starts only where the C library (glibc) is at least as new as on the system
it was built on. The script therefore builds on an old system in a container: its worker, built on
AlmaLinux 8 (glibc 2.28), also starts on Ubuntu 20.04 and Debian 11, and it holds no path of your
computer. Without docker, `cargo build --locked --offline --release -p easylabs-worker` builds one
for systems as new as yours; built on Ubuntu 24.04, it does not start on Ubuntu 22.04. What a
worker needs is the last line of `objdump -T easylabs-worker | grep -o 'GLIBC_[0-9.]*' | sort -Vu`.

### What another machine needs

- Linux on x86_64, with a C library (glibc) that is new enough for the worker (see above).
- An SSH server that lets you in with a key. `ssh` has to know the key of the machine already, so
  connect to it once by hand, and accept its key only if the fingerprint is the right one.
- To compute on its graphics card: Vulkan. On the machine, `vulkaninfo --summary` (package
  `vulkan-tools`) has to list the card by its name. `llvmpipe` is no card but a program that draws
  on the processor. That `nvidia-smi` lists the card is not enough.

Without a card it can use, EasyLabs refuses a run for the graphics card with `EL-API-401` before the
first step. It never turns to the processor on its own.

A container often gets an NVIDIA card for computing with CUDA only, and `nvidia-smi` lists it there
all the same. For Vulkan, the variable `NVIDIA_DRIVER_CAPABILITIES` has to name `graphics` (or be
`all`) when the container is created; setting it later changes nothing. The container also needs
the package `libvulkan1`, and often `libegl1` (their names on Debian and Ubuntu).

To try a machine of yours, run the tests in `crates/easylabs-cli/tests/real_machine.rs` against it.
They compute small runs there, break the connection, continue a run and remove what they put there.
The head of the file says how to name the machine and how to start them.

### A machine that ends a run when the connection ends

A run on another machine goes on without a connection, unless the system there ends every
program of an account when it logs out. With systemd that is the setting `KillUserProcesses` of
the login service. Ask for it on the machine:

```
busctl get-property org.freedesktop.login1 /org/freedesktop/login1 org.freedesktop.login1.Manager KillUserProcesses
```

`b false` means that runs go on. With `b true` a run ends with the connection, and what it did
after its last checkpoint is lost. Whoever administers the machine can set
`KillUserProcesses=no` in `/etc/systemd/logind.conf`, or exempt your account there with
`KillExcludeUsers`. EasyLabs neither checks nor changes this setting.

### Paths in the programs

A compiled program contains the source paths of its dependencies, for example in panic
messages, and with them the name of your user folder (the cargo cache usually lives under
it). The cargo setting `trim-paths` that would remove them is not stable in cargo 1.99.
`tools\cap\cargo.ps1` therefore adds `--remap-path-prefix` for every release build
(`--release`, `-r` or `--profile release`): the workspace folder becomes `/easylabs`, the
cargo home `/cargo` and the rustup home `/rustup`. Set `EASYLABS_KEEP_PATHS=1` to switch
this off. A release build with plain `cargo` keeps the local paths.

Debug builds always contain local paths (in their debug information); do not hand them on.

## The licence bundle

Whoever hands on the programs must hand on, with them, the licence texts and copyright
notices of the work of others built into them, and for the packages under the Mozilla Public
License 2.0 say where their source code is. All of it goes into one text file,
`THIRD-PARTY-LICENSES.txt`, which is generated for every release and not kept in the
repository. After the release build:

```
cargo run --locked --offline -p easylabs-publish-check -- bundle --out target\licence-bundle\THIRD-PARTY-LICENSES.txt
cargo run --locked --offline -p easylabs-publish-check -- --root target\licence-bundle --no-cargo --no-tree --allow tools\publish-check\allow-bundle.txt
```

Then ship `target\licence-bundle\THIRD-PARTY-LICENSES.txt` in the same folder as the programs.
The window "About EasyLabs" of `easylabs-gui` shows it from there. Without the file it says so
and lists names, versions and licences from `THIRD-PARTY-NOTICES.md`, which is built into the
program; a file that is damaged or not of this layout is refused as a whole. The test
`tests/window_reads_bundle.rs` of `easylabs-publish-check` reads a freshly made bundle with the
reader of the window: a change of the layout has to change both.

That is the file for the programs for Windows; `bundle --for linux` and `bundle --for macos` make
those for the programs for Linux and for macOS.

The first command reads `Cargo.lock`, the package sources in the cargo cache (so
`cargo fetch --locked` must have run on this computer), `LICENSE`, `assets/fonts` and
`THIRD-PARTY-NOTICES.md`, and writes:

1. the licence of EasyLabs;
2. the fonts of `assets/fonts` with their licence files;
3. code and data taken over into a crate of the programs (the parts of
   `THIRD-PARTY-NOTICES.md` between `<!-- licence-bundle: begin <crate> -->` and
   `<!-- licence-bundle: end -->`, when that crate is part of the programs);
4. every package built into `easylabs.exe`, `easylabs-worker.exe` and `easylabs-gui.exe`:
   name, version, licence as the package states it, its crates.io page, its repository and
   its licence and notice files, word for word. The packages are those `cargo tree` resolves
   for `x86_64-pc-windows-gnu` (`x86_64-unknown-linux-gnu`, `aarch64-apple-darwin`) with the features
   of the release build, together with the packages that only run while building (build-dependencies
   and procedural macros, for every platform, so that the list does not depend on the computer).
   Test-only packages and packages of other platforms are left out. What the worker for Linux holds
   beyond them, and the notices of the Rust standard library and of the MinGW-w64 runtime, are
   written by hand in sections 2.5 to 2.7 of `THIRD-PARTY-NOTICES.md` and come with part 3: look at
   them when `Cargo.lock` or the toolchain changes;
5. the licence texts, each printed once and referred to as `[T1]`, `[T2]`, ...

Where a package contains no text of a licence it is under, the standard text of that licence
is added and marked as such. It is taken from another package of the lock file: the most
common file that holds only that licence and names no copyright holder. When no package has
such a text, the package is reported as open.

The command ends with exit status 0 when nothing is open and 1 when something is (the file is
written all the same), and it lists what is open: a package without any licence text, a
licence that is not on the list of licences compatible with MIT, a licence file that is not
UTF-8, a font without its row in `THIRD-PARTY-NOTICES.md`, or a difference between the
packages of the bundle and those marked "yes" in `THIRD-PARTY-NOTICES.md` (its marks speak of the
programs for Windows; for Linux and macOS, a package that file does not name). After a change of
`Cargo.lock`, update that list first with
`cargo run --locked --offline -p easylabs-publish-check -- --write-notices`. The same lock file
always gives the same bundle, byte for byte; it holds no paths of the computer it was made on.
The test `tests/bundle.rs` of `easylabs-publish-check` checks all of this on every test run.

The second command checks the folder of the bundle for traces of the computer and its user,
like the check of the source tree; `allow-bundle.txt` excuses what a file of licence texts
must contain (copyright lines and addresses of others).

## The package for Windows

People who do not build EasyLabs themselves get one ZIP file. After the release build (through
`tools\cap\cargo.ps1`, so that no local path is in the programs) and the licence bundle:

```
powershell -NoProfile -ExecutionPolicy Bypass -File tools\package\package.ps1
```

It checks that everything fits together and puts it into `target\package`: the folder
`EasyLabs-<version>-windows-x86_64` with the three programs, the licence files, the fonts, a
`README.txt` in English and German and `easylabs-files.json`, the list of all files with their
sizes and checksums; a ZIP file of that folder, which is called `EasyLabs` in it, and the SHA-256
checksum of the ZIP file. It builds nothing and replaces nothing; only the copy of
`easylabs-gui.exe` in the folder gets the symbol the Explorer shows (`set-symbol.ps1`). With
`-LinuxWorker <file>` the worker built for Linux goes along; without it, the package computes on
the computer it is on and not on another machine, and its `README.txt` says so.

Check the folder for traces of the computer and its user before you hand it on:

```
cargo run --locked --offline -p easylabs-publish-check -- --root target\package\EasyLabs-<version>-windows-x86_64 --no-cargo --no-tree --allow tools\publish-check\allow-package.txt
```

## The package for Linux

It is one `tar.gz` file with the same content, made on Linux. This needs docker, the toolchain of
`rust-toolchain.toml` and the dependencies (`cargo fetch --locked`).

```
bash tools/package/linux-programs.sh target/linux
bash tools/package/linux-worker.sh target/linux
cargo run --locked --offline -p easylabs-publish-check -- bundle --for linux --out target/licence-bundle/THIRD-PARTY-LICENSES.txt
bash tools/package/package.sh target/linux
```

The window and the command line are built on Ubuntu 22.04 in a container, so they start there and on
newer systems: they need glibc 2.35 or newer. They hold the OpenSSL of Ubuntu 22.04, because the
systems differ in the version they have; a correction of OpenSSL therefore reaches people with the
next version of EasyLabs. The worker is the one for other machines (glibc 2.28), and it computes the
runs on this computer too. `package.sh` checks all of that, and that no path of your computer is in
the programs, before it puts them into `target/package`.

An update reads this file, too ([below](#updates-with-one-click)). So `package.sh` puts the list of
its files, `easylabs-files.json`, in front of all others, and nothing but plain files and folders goes
in.

`tools/package/try-package.sh <file>` unpacks the package, makes a project and trains it.
`tools/package/try-on-systems.sh <file> <folder>` does so in fresh containers of Ubuntu, Debian and
Fedora, opens the window there under X11 and under Wayland, and leaves a picture of it in the folder.
With the names of systems behind it, such as `debian:12`, it takes only those.

On its own the window writes two small files outside its folders, `easylabs-gui.desktop` and
`easylabs-gui.png` in `~/.local/share/applications`: its entry in the menu of the desktop. It does so
only when the person leaves the tick at the first start or asks for it in the settings, which also
remove it. An entry whose folder is gone is not shown by the desktop.

## The package for macOS

It is one disk image (a `dmg` file) with the program `EasyLabs.app`, made on a Mac with an Apple chip.
This needs the command line tools of Xcode, the toolchain of `rust-toolchain.toml`, the dependencies
(`cargo fetch --locked`) and the worker for other machines, which `linux-worker.sh` builds on Linux.

```
bash tools/package/macos-programs.sh target/macos
cargo run --locked --offline -p easylabs-publish-check -- bundle --for macos --out target/licence-bundle/THIRD-PARTY-LICENSES.txt
bash tools/package/package-macos.sh target/macos <worker for other machines>
```

The programs are built for macOS 13, so they should start there and on every newer system; so far they
have been tried on macOS 15 and 26. The oldest system stands in `tools/package/Info.plist`, together
with what macOS says when it asks the person whether EasyLabs may use a folder or the network.
`package-macos.sh` checks the programs, also that no path of your computer is in them, before it puts
the image into `target/package`.

An Apple chip starts no program without a signature. The one of this package is made on your computer
and names nobody, so macOS wants the person to allow EasyLabs once
([First steps](first-steps.md#1-get-easylabs-and-start-it)). In a signed program only programs may lie
in `Contents/MacOS`; the typefaces, the licences and the worker for other machines are in
`Contents/Resources`. The list of the files for an update, `easylabs-files.json`, lies there as well.
It leaves out what only the signature can vouch for: the window, which holds the signature itself, and
`Contents/_CodeSignature/CodeResources`.

`tools/package/try-package-macos.sh <file>` checks the image, copies the program out of it, makes a
project and trains it. With the name of a picture behind it, it also opens the window, takes a picture
of it and quits the program. It cannot try how macOS asks about a file from the internet.

## Updates with one click

EasyLabs puts a newer version in its own place, but only if the owner of the project signed it. Beside
each package of a release, the ZIP file, the `tar.gz` file and the disk image, lies a small text file,
`<name of the package>.signed`: a signature, the version, the system, the size and the checksum of the
package, and what changed. The window shows this text before it downloads the version, and nothing of
the list of releases. On Windows and Linux an update exchanges the files one by one, as
`easylabs-files.json` names them. The signature of a Mac program covers everything in it, so there
the whole of `EasyLabs.app` is exchanged in one step. macOS itself opens the disk image for that, but
only after our signature and the checksum were right.

- **The keys.** `tools\package\new-update-keys.ps1` makes them once: a main key that signs every
  release, and a spare one for the day the main key is lost or stolen. Both stay with the owner: the
  main key on their computer, where only their account on Windows opens it, the spare one on a USB
  stick in a safe place, with which releases can be signed on any computer. Their public halves stand
  in `crates/easylabs-update/src/keys.rs`. As long as there are none, EasyLabs tells of a newer
  version and shows its download page, but does not replace itself. A version knows the keys that were
  in its source when it was built, so they have to be there before the first version that is to
  update itself.
- **If a key is lost or stolen,** the other one has to stay: a version that is out knows the two keys
  of its own source and refuses whatever a third one signed. Make a new pair in another folder and
  take only its spare key. If the main key is gone, the old spare key takes its place for good: its
  line becomes `MAIN_KEY`, the new spare key becomes `SPARE_KEY`, and the old spare key signs this
  release and every one after it (`-Key`). If the spare key is gone, only `SPARE_KEY` changes.
- **If both are gone,** nobody can sign for the versions that are out any more. Put both lines of a
  new pair into the source, publish that version without a signature, and say on the page of the
  project that everybody has to download it by hand once: the versions before it refuse it and advise
  against it, because they cannot tell it from the work of somebody who took over the page. From then
  on updates work as before. A copy of the spare key in a third place, for example an online safe that
  only its owner can open, keeps that day away.
- **The signature.** `tools\package\sign-release.ps1` signs the draft of a release on the computer of
  the owner, before it is published ([CONTRIBUTING.md](../CONTRIBUTING.md#for-maintainers)): all three
  packages, or none.
- **A build of your own** never replaces itself: it has no list of its files
  (`easylabs-files.json`), which only a package has.

### Trying out an update

The tests of `easylabs-update` play an update through between small programs of their own, and end
it before every single step. To see it with the real programs, make two packages of different
versions and walk through it on your own computer; nothing is sent anywhere.

The window of the older one takes its releases from a server on this computer, and the key that signs
them from outside. That is the feature `local-releases-for-tests`. A build without debug assertions
refuses it, the scripts pack such a window only when they are told that it is for a trial, and nobody
else gets it.

**On Linux and on a Mac** nobody has to press a button. Make the package first, as described above.
Then, with PowerShell 7 (`pwsh`) installed, which signs it:

```
bash tools/package/older-version.sh <tar.gz file or disk image> target/update
bash tools/package/try-update.sh target/update
bash tools/package/try-update.sh --cut target/update
```

The first script builds this source once more under a lower version number, which stands in `Cargo.toml`
and `Cargo.lock` until it ends, and signs the package with a key of its own that it throws away. The
second one opens that older version. Its window goes to the newer one by itself, and afterwards the
script holds every file against the package. With `--cut` it ends EasyLabs in the middle of the
exchange, as when the power goes; the older version has to be back then, whole.
`tools/package/try-on-systems.sh --update target/update <folder>` does both in the fresh containers of
the package for Linux. The workflow `release` does all of it when it rehearses.

**On Windows** you press the buttons. In PowerShell 7, in a copy of the source that you delete
afterwards:

```
$env:CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS = 'true'
tools\cap\cargo.ps1 "build --locked --offline --release -p easylabs-cli -p easylabs-worker -p easylabs-gui --features easylabs-gui/local-releases-for-tests"
tools\package\package.ps1 -ForTrial
```

`package.ps1` also needs the licence bundle (above). Then write a higher version into `Cargo.toml`,
for example `0.1.0-alpha.2` after `0.1.0-alpha.1`, run `cargo update --workspace --offline`, make the
licence bundle again and repeat the last two commands. Both ZIP files are now in
`target\package-trial`:

```
tools\package\try-update.ps1 -From <ZIP file of the older version> -To <ZIP file of the newer one>
tools\package\try-update.ps1 -From <ZIP file of the older version> -To <ZIP file of the newer one> -Cut
```

The script opens the older version, and you choose "Check for updates" in the menu "View" and then
"Update now". Afterwards it holds every file against the newer package. `-Cut` is what `--cut` is
above.

### The way to GitHub

Neither the tests nor these trials go to the internet. Whether a system finds the way to GitHub, its
certificates above all, shows a small program that asks for the releases of a project and loads a file
of one of them, as an update does:

```
cargo run --locked -p easylabs-update --example ask_github -- cli/cli v2.65.0 gh_2.65.0_checksums.txt
```

Run it after a change to the connections, on every system it concerns: EasyLabs that cannot reach GitHub
cannot update itself to a version that can.
