#!/bin/sh
# Makes a release of the version in Cargo.toml:
#
# 1. builds the Linux packages and the Windows MSI (packaging/linux/build.sh,
#    packaging/windows/build-msi.sh);
# 2. lists their checksums in SHA256SUMS and signs it into SHA256SUMS.sig
#    with the release key: RedForge's updater installs only files whose
#    checksum is in a list that key signed;
# 3. takes the version's section of CHANGELOG.md as the release's notes
#    (the updater shows them);
# 4. with --publish, makes the GitHub release from the tag (pushed first)
#    with those notes and files.
#
#   packaging/release.sh [--skip-build] [--publish]
#
# --skip-build uses the packages already in target/dist and target/msi.
# Everything goes in target/release-<version>/.
#
# The key's secret half is $REDFORGE_SIGNING_KEY, or by default
# ~/.config/redforge-release/update-signing.key (made with
# `cargo run -p rf-app --example release_key -- keygen <file>`). Keep a copy
# of it somewhere safe: without it no update can be signed, and the
# RedForges out there would only take one signed by a key they know.
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

die() {
  echo "release: $*" >&2
  exit 1
}

publish=false
build=true
for arg in "$@"; do
  case "$arg" in
    --publish) publish=true ;;
    --skip-build) build=false ;;
    *) die "usage: $0 [--skip-build] [--publish]" ;;
  esac
done

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
tag="v$version"
key="${REDFORGE_SIGNING_KEY:-$HOME/.config/redforge-release/update-signing.key}"
out="$root/target/release-$version"
public="$(grep -o '"[0-9a-f]\{64\}"' crates/rf-app/src/update/release.rs | head -1 | tr -d '"')"

# What has to be there before anything is built.
[ -f "$key" ] || die "no signing key at $key (REDFORGE_SIGNING_KEY)"
[ -n "$public" ] || die "no public key in crates/rf-app/src/update/release.rs"
grep -q "^## \[$version\]" CHANGELOG.md || die "CHANGELOG.md has no [$version] section: move [Unreleased] into it first"
if $publish; then
  command -v gh >/dev/null || die "publishing needs the GitHub CLI (gh)"
  git rev-parse -q --verify "refs/tags/$tag" >/dev/null || die "no tag $tag: git tag $tag"
  git ls-remote --exit-code --tags origin "refs/tags/$tag" >/dev/null || die "the tag isn't on GitHub: git push origin master $tag"
  ! gh release view "$tag" >/dev/null 2>&1 || die "the release $tag is on GitHub already"
fi

if $build; then
  packaging/linux/build.sh all
  packaging/windows/build-msi.sh
fi

files="target/dist/redforge-$version-x86_64-linux.tar.gz
target/dist/RedForge-$version-x86_64.AppImage
target/dist/redforge_$version-1_amd64.deb
target/msi/RedForge-$version-x64.msi"
rm -rf "$out"
mkdir -p "$out"
for f in $files; do
  [ -f "$f" ] || die "$f isn't there (build it, or drop --skip-build)"
  cp "$f" "$out/"
done

# The checksums, signed, and the signature checked against the app's key.
(cd "$out" && sha256sum -- *.tar.gz *.AppImage *.deb *.msi > SHA256SUMS)
cargo run -q -p rf-app --example release_key -- sign "$key" "$out/SHA256SUMS"
cargo run -q -p rf-app --example release_key -- verify "$public" "$out/SHA256SUMS" ||
  die "the signature doesn't match the app's public key: is $key the right key?"

# The notes: the version's section, without its heading and the links.
awk -v head="## [$version]" '
  index($0, head) == 1 { on = 1; next }
  on && /^## \[/ { exit }
  on && /^\[[^]]*\]: / { next }
  on { print }
' CHANGELOG.md | sed -e '/./,$!d' > "$out/notes.md"
[ -s "$out/notes.md" ] || die "the [$version] section of CHANGELOG.md is empty"

echo "release: $out"
ls -l "$out"

if $publish; then
  (cd "$out" && gh release create "$tag" --verify-tag --title "Release $tag" --notes-file notes.md \
    -- *.tar.gz *.AppImage *.deb *.msi SHA256SUMS SHA256SUMS.sig)
  echo "release: published $tag"
else
  echo "release: to publish, run it again with --publish (or --skip-build --publish)"
fi

tarball_sum="$(grep 'x86_64-linux.tar.gz' "$out/SHA256SUMS" | cut -d' ' -f1)"
echo "release: the AUR's redforge-bin takes the tarball's checksum $tarball_sum"
