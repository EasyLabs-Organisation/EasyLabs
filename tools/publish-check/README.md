# easylabs-publish-check

Checks the source tree before it is published and lists, with file and line, everything that
must be fixed or excused first. It needs no network; the dependency rules run
`cargo metadata --offline --locked` and `cargo tree --offline --locked`.

```
cargo run --locked --offline -p easylabs-publish-check -- --git
```

Exit status 0 when nothing is found, 1 when something is, 2 on errors. `--help` lists the
options. Without `--git` every file on disk is checked, also files git ignores.

## What it checks

1. **Traces of a person or machine**: local paths that name a user folder
   (`C:\Users\<name>`, `/c/Users/<name>`, `/home/<name>`, `/Users/<name>`); the user name,
   computer name and home folder of the person running the check (read from the environment
   at run time, never written anywhere; the output shows `<user>`, `<host>`, `<home>`);
   e-mail addresses outside a neutral list (`example.com` and the like); and whatever a list
   of your own names (see below).
2. **Language**: German text (umlauts, `ß` or common German words) in code, comments,
   documentation and file names. German user texts are wanted in these places only:
   - whole files: `crates/*/locales/de.toml`, `crates/*/locales/*.de.toml`,
     `crates/*/texts/*.de.json` (their comments are still checked);
   - `de` values: `crates/easylabs-learn/content/**/*.toml`,
     `crates/easylabs-std/templates/*/template.json`,
     `crates/easylabs-components/catalog/components.json`.

   German in comments is reported as `non-english`, German in strings and data as
   `non-english-literal` (tests of the German texts are excused in the allow-list).

   `hidden-character` reports what a reader cannot see: control characters, marks that turn
   the writing direction, characters without a width, and Cyrillic letters in Latin words.
3. **Files**: model and dataset files, archives, binaries, key files, leftovers of failed
   snapshot comparisons (`*.new.png`, `*.diff.png`), editor and system files, `.bin` files
   above 64 KiB, any file above 512 KiB that is not a known asset; the project licence, a
   licence statement in every crate manifest, a licence file next to every font, an entry in
   `THIRD-PARTY-NOTICES.md` for every font and asset, and copyright lines of others in files
   the notices do not name.
4. **Secrets**: private key headers, GitHub, Hugging Face, AWS, Google, Slack and other API
   tokens, OAuth client ids and secrets, and values assigned to names like `password` or
   `api_key`.
5. **Dependencies**: every package in `Cargo.lock` (all platforms) has a licence that allows
   distribution under MIT, and the generated list in `THIRD-PARTY-NOTICES.md` matches the
   lock file exactly: no package missing, no licence different, no package that is no longer
   used, and the last column says correctly whether the package is built into the Windows
   programs (see below). `--write-notices` rewrites that list.

## A list of your own

`--deny <file>` or the variable `EASYLABS_PUBLISH_DENY` names a file with one entry per line;
lines that start with `#` are comments. Without such a file these rules find nothing.

| Entry | What it does |
|---|---|
| `name <word>` | finds the word, also in binary files |
| `url <address>` | finds the address and everything below it; `owner/name` is not found in `owner/name-more` |
| `pattern <regular expression>` | finds the text, but not in German user texts; in comments and prose also from one line into the next |
| `comment-pattern <regular expression>` | the same, in comments and prose only |
| `except <path pattern> [<text>]` | the patterns do not count in these files or, with a text, in their lines that contain it |
| `folder <name>` | leaves out this folder at the top of the tree |

## The licence bundle

```
cargo run --locked --offline -p easylabs-publish-check -- bundle --out <file>
```

writes `THIRD-PARTY-LICENSES.txt`, the file with the licence texts and notices that ships
with the programs for Windows, and lists what keeps it from being complete (exit status 1
then). With `--for linux` or `--for macos` it is the one for the programs for Linux or macOS.
`docs/building.md` describes what it holds and how a release uses it.

The packages built into the programs are computed in `src/selection.rs` from two runs of
`cargo tree` over `easylabs-cli`, `easylabs-worker` and `easylabs-gui`: the packages compiled for
`x86_64-pc-windows-gnu`, `x86_64-unknown-linux-gnu` or `aarch64-apple-darwin` with the features of
that build, and everything below a build-dependency or procedural macro, for every platform. For
macOS a third run adds what the worker for Linux holds, which goes into that package, too.
Test-only packages and packages of other platforms are left out. The marks in
`THIRD-PARTY-NOTICES.md` speak of the programs for Windows; of the packages for Linux and macOS it
has to name every one.

To check the folder the bundle is written to, run the checker on that folder with
`--no-cargo --no-tree --allow tools/publish-check/allow-bundle.txt`: `--no-tree` skips the
rules that only make sense for the source tree (project licence, manifests, notices).

## Exceptions

`allow.txt` holds the justified exceptions, each with its reason in a comment. An entry
names a rule, a path pattern and optionally a text the finding must contain. Entries that
excuse nothing are reported, so the list stays short.

The patterns are heuristics. A clean result means none of these patterns matched, not that
the tree was read by a person.
