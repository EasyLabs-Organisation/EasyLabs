# Contributing to EasyLabs

Thank you for your interest. EasyLabs is in early development, so the code moves quickly, and it is
best to talk about larger changes in an issue before you start.

## Your first change

Small changes are very welcome, such as a typo, a clearer sentence or a fix for a mistake you ran
into, and they need no issue first. Fork the repository on GitHub, make a branch for your change in
your copy, and open a pull request against `main` when you are done. A draft is fine if you would
like an opinion early.

## Before you open a pull request

1. Build as described in [docs/building.md](docs/building.md).
2. Run the checks. Nobody else runs them for you, and nothing on GitHub starts by itself:

   ```
   cargo fmt --all --check
   cargo clippy --locked --offline --workspace --all-targets -- -D warnings
   cargo test --locked --offline --no-fail-fast -p <crate>
   cargo run --locked --offline -p easylabs-publish-check -- --git
   ```

   Test the crates you changed and those that build on them. The tests of the whole workspace
   take an hour or more, and all their programs together about 90 GB of disk space.
   `.github/scripts/test-in-parts.ps1` (for PowerShell 7.4 or newer) runs them in parts that it
   deletes again.

   On Windows, `cargo fmt --all --check` can fail with "os error 206"; see
   [docs/building.md](docs/building.md) for the way around it.

3. Add or change tests with the code. A bug fix comes with a test that fails without it.

4. If you change how the window looks, tests that compare it with stored pictures
   (`crates/*/tests/snapshots`) fail and name the folder with the new picture and the difference.
   Look at both. If the change is meant, draw the pictures again and commit them with the code: on
   Linux, set `UPDATE_SNAPSHOTS=true` for the `cargo test` of that crate. The stored pictures come
   from Linux; Windows draws a few colours a step or two differently (see `kittest.toml`), and on
   macOS none are compared. Without Linux at hand, run that test in the workflow `ci` of your fork: a
   failed run keeps the new pictures as an artifact. In a new fork, the tab "Actions" first asks
   whether workflows may run.

## How the code is written

- **English** in code, comments, documentation, file names, commit messages and branch
  names. German belongs only in what a person reads in German: the user texts (`locales/*de.toml`,
  `texts/*.de.json` and the `de` values of the lesson, template and catalog files), the files with
  `.de.` in their name, such as `README.de.md` and the scripts a new block starts as, the German
  sample data, and the README of each package. The publication check enforces this;
  `tools/publish-check/allow.txt` lists the exceptions with their reasons.
- **Dependencies** are exact pins (`=x.y.z`) in the workspace `Cargo.toml`, and
  `Cargo.lock` is committed. A new dependency needs a license that allows distribution
  under MIT; add it to [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) with
  `cargo run --locked --offline -p easylabs-publish-check -- --write-notices`.
- **No `unsafe`** outside `easylabs-caps`; there every `unsafe` block states why it is sound.
- **Errors** have stable codes; a new code gets its explanation in English and German in
  `crates/easylabs-i18n/locales/`.
- **User texts** go into the locale files, never into the code, and exist in English and
  German. If you do not write German, say so in the pull request, and somebody else adds it.
- **No network** without a click: nothing in EasyLabs may open a connection the person did
  not ask for.
- Tests must never touch the real settings folders of the person running them
  (`%APPDATA%\EasyLabs`, `%LOCALAPPDATA%\EasyLabs`) or their projects
  (`%USERPROFILE%\EasyLabs Projects`); use `EASYLABS_HOME` or a temporary folder.

## For maintainers

**Checks on GitHub** are there for whoever wants them and start only by hand. Under "Actions", the
workflow `ci` runs any part of the checks: on Linux, on Windows, on macOS or on all three, everything,
one group of crates or single crates. The head of `.github/workflows/ci.yml` shows the same for the
command line.

**A release** is built on GitHub, never on the computer of a person:

1. Choose the version. A pre-release has a suffix, such as `0.1.0-alpha.1`. The check for a newer
   version offers pre-releases only to people who use one.
2. Write the version into `Cargo.toml`, bring `Cargo.lock` along with
   `cargo update --workspace --offline`, and add the day to its part of `CHANGELOG.md`, like
   `## 0.1.0-alpha.2 (2027-01-31)`. `tools/package/check-release.ps1` names the other places
   that still need it. If `STANDARD_BLOCKS_REVISION` in `crates/easylabs-engine` was raised since
   the last version, say so first there: a run stopped with an older version cannot go on with this
   one.
3. Under "Actions", start the workflow `release`. It builds the programs for Windows, Linux and
   macOS, packs them, tries every package and puts them up as a draft that only maintainers see.
   Nothing is public yet. With `rehearse` it stops before the draft, so that you can try the way
   without a release, and `systems` limits such a rehearsal to one system. On Linux and macOS a
   rehearsal also walks through an update to the new package. The pictures of the window on each Linux
   system and on macOS are kept with the run: look at them.
4. Download the files from the draft and try them on other computers.
5. The owner of the project signs the draft on their own computer, with this state of the source and
   the main key: `pwsh tools\package\sign-release.ps1 -Version 0.1.0-alpha.1`. It shows what is
   signed, asks once and adds the signed texts to the draft: those of all three packages, or none. No
   server and no workflow has the key.
6. Publish the draft. It has to be signed by then: EasyLabs refuses a release without a signature and
   tells people not to download it by hand either.

A release that is out is not changed any more. A mistake gets a new version.
[docs/building.md](docs/building.md#updates-with-one-click) says where the keys come from and how to
try out an update.

## License of contributions

EasyLabs is released under the [MIT License](LICENSE). By contributing you agree that your
contribution is released under the same license, with the copyright line "The EasyLabs
authors".

Please follow the [code of conduct](CODE_OF_CONDUCT.md). Report security problems as
described in [SECURITY.md](SECURITY.md), not in a public issue.
