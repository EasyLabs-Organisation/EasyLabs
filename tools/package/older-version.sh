#!/usr/bin/env bash
# Makes everything for a walk through an update to a finished package (try-update.sh): an older
# version of EasyLabs that takes its releases from this computer, and the package as such a release,
# signed with a key of its own that is thrown away at once. Runs on Linux and on a Mac.
#
#   bash tools/package/older-version.sh <tar.gz or dmg file> <folder>
#
# The file comes from package.sh or package-macos.sh, and the folder it was made of lies beside it.
# The older version is built from this source under another number: for that, Cargo.toml and
# Cargo.lock change until this script ends, so let nothing else build here meanwhile.
# Needed on this computer is what linux-programs.sh or macos-programs.sh needs, the licence bundle
# of the package, and PowerShell 7 (pwsh) for the scripts that sign. Nothing is sent anywhere.
#
# <folder> must be empty or missing. Afterwards it holds the package of the older version, the
# folder "release" with the newer one, its signed text and the list of releases, the public key,
# and the server for them (crates/easylabs-update/examples/local_releases.rs).
#
# Exit codes: 0 done, 1 something is missing or does not fit.
set -euo pipefail
export LC_ALL=C
stop() { echo "older-version.sh: $1" >&2; exit 1; }
tools=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$tools/../.." && pwd)
[ $# -eq 2 ] && [ -f "$1" ] || stop 'the package or the folder is missing'
name=$(basename "$1")
package=$(cd "$(dirname "$1")" && pwd)/$name
case $name in
  EasyLabs-*-linux-x86_64.tar.gz)
    system=linux-x86_64
    worker=${package%.tar.gz}/easylabs-worker
    ;;
  EasyLabs-*-macos-arm64.dmg)
    system=macos-arm64
    worker=${package%.dmg}/EasyLabs.app/Contents/Resources/remote/linux-x86_64/easylabs-worker
    ;;
  *) stop "$name is not the name of a package for Linux or macOS" ;;
esac
version=${name#EasyLabs-}
version=${version%-"$system".*}
# Lower than every version there ever was. Its suffix has EasyLabs ask for pre-releases, too.
older=0.0.1-trial.1
[ -f "$worker" ] || stop "$worker is missing; the script that made the package leaves it there"
command -v pwsh > /dev/null || stop 'PowerShell 7 (pwsh) is missing; the scripts that sign a release need it'
bundle=$root/target/licence-bundle/THIRD-PARTY-LICENSES.txt
[ -f "$bundle" ] || stop 'the licence bundle is missing (docs/building.md, "The licence bundle")'
mkdir -p "$2"
out=$(cd "$2" && pwd)
[ -z "$(ls -A "$out")" ] || stop "$out is not empty"

# --- The older version -----------------------------------------------------------------------
keep=$(mktemp -d "${TMPDIR:-/tmp}/easylabs-older-XXXXXXXX")
back() {
  # With the times they had: cargo and the scripts that pack go by them.
  cp -p "$keep/Cargo.toml" "$keep/Cargo.lock" "$root"
  rm -rf -- "$keep"
}
cp -p "$root/Cargo.toml" "$root/Cargo.lock" "$keep"
trap back EXIT
sed "/^\[workspace\.package\]/,/^\$/s/^version = \".*\"\$/version = \"$older\"/" "$keep/Cargo.toml" > "$root/Cargo.toml"
grep -qxF "version = \"$older\"" "$root/Cargo.toml" || stop 'Cargo.toml has no version to change'
(cd "$root" && cargo update --workspace --offline)
# The work of others in it is the same as in the newer version.
touch "$bundle"
programs=$keep/programs
if [ "$system" = macos-arm64 ]; then
  bash "$tools/macos-programs.sh" --for-trial "$programs"
  bash "$tools/package-macos.sh" --for-trial "$programs" "$worker" "$out"
else
  bash "$tools/linux-programs.sh" --for-trial "$programs"
  install -m 755 "$worker" "$programs/easylabs-worker"
  bash "$tools/package.sh" --for-trial "$programs" "$out"
fi
rm -rf -- "$out/EasyLabs-$older-$system"
install -m 755 "$programs/local-releases" "$out/local-releases"

# --- The newer one, as a release of this computer ---------------------------------------------
release=$out/release
mkdir "$release"
cp "$package" "$release/$name"
case $version in *-*) suffix=true ;; *) suffix=false ;; esac
told='This version came with one click.'
printf '[{"tag_name": "v%s", "name": "EasyLabs %s", "draft": false, "prerelease": %s, "published_at": "2026-01-01T00:00:00Z", "body": "%s"}]\n' \
  "$version" "$version" "$suffix" "$told" > "$release/releases.json"
printf '%s\n' "- $told" > "$keep/changes.txt"
# Signed by the script that signs every release, with a key that nobody but this walk knows.
TOOLS=$tools KEYS=$keep/keys PACKAGE=$release/$name VERSION=$version CHANGES=$keep/changes.txt \
  pwsh -NoProfile -NonInteractive -Command '
    $ErrorActionPreference = "Stop"
    $passwords = 1, 2 | ForEach-Object { ConvertTo-SecureString ([guid]::NewGuid().ToString()) -AsPlainText -Force }
    & "$env:TOOLS/new-update-keys.ps1" -Out $env:KEYS -MainPassword $passwords[0] -SparePassword $passwords[1] | Out-Null
    if ($LASTEXITCODE) { exit 1 }
    & "$env:TOOLS/sign-release.ps1" -Version $env:VERSION -Package $env:PACKAGE -Changes $env:CHANGES -Key "$env:KEYS/easylabs-main-key.pem" -Password $passwords[0]
    exit $LASTEXITCODE' || stop 'the newer package was not signed, see above'
sed -n 's/^.*MAIN_KEY: &str = "\([0-9a-f]\{128\}\)".*$/\1/p' "$keep/keys/public-keys.txt" > "$out/public-key"
[ -s "$out/public-key" ] && [ -s "$release/$name.signed" ] || stop 'the newer package has no signature'
(cd "$out" && find . -type f | sort)
echo "Ready to go from $older to $version: bash tools/package/try-update.sh $2"
