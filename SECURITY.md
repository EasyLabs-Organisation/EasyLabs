# Security policy

## Supported versions

Security fixes go into the main branch and from there into the next release. Releases that are
already out are not changed, so please use the newest one.

## Reporting a vulnerability

Please do not report security problems in a public issue.

Report them privately with the button "Report a vulnerability" in the tab "Security" of this
repository (GitHub private vulnerability reporting). Only the maintainers see such a report.

Please include what you found, how to reproduce it, and which version or commit you used.
We will confirm that we received the report, keep you informed while we work on a fix, and
name you in the release notes if you wish.

## Scope

Of special interest are ways in which EasyLabs could:

- run code from a project, a block, a script or a downloaded file without the person's
  consent, or outside the sandbox and resource cap meant for it;
- write outside the folders it was given, or read files it was not given;
- open a network connection the person did not ask for, or pass on personal data;
- accept a damaged or manipulated file (project, weights, dataset, component) as valid;
- take a program for an update of its own that the owner of the project did not sign, or be left
  without a whole version by an update.

## How a release is signed

EasyLabs replaces itself only with a release that carries a signature of this project: ECDSA on the
curve P-256 over a SHA-256 checksum, in the file `<name of the package>.signed` beside each package:
the ZIP file for Windows, the `tar.gz` file for Linux and the disk image for macOS. The signature
stands for the version, the system, the size and the checksum of that package, so an old release under
a new name is refused as well. EasyLabs reads that small file first. Without a valid signature in it,
no package is downloaded, unpacked, opened or started.

The public keys are in `crates/easylabs-update/src/keys.rs`. Their private halves belong to the
owner of the project alone; no server and no workflow has them. The main key signs. It lies
encrypted on the computer of the owner, where only their account opens it. The spare key is kept
apart from it, on a USB stick in a safe place, and signs nothing as long as the main one is there.
If that is lost or stolen, the spare key takes its place for good, and a new one becomes the spare.
