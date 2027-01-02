#!/usr/bin/env bash
# Publish only verified native tag assets; never modify an existing public release.
set -euo pipefail
: "${VERSION:?VERSION is required}"
: "${TAG:?TAG is required}"
: "${GITHUB_REF:?GITHUB_REF is required}"
[[ "$TAG" == "v$VERSION" && "$GITHUB_REF" == "refs/tags/$TAG" ]]
[[ "$(git rev-parse --verify "refs/tags/$TAG^{commit}")" == "$(git rev-parse HEAD)" ]]
verify="packaging/verify_native_release.py"
python "$verify" "$VERSION" --directory dist

linux="WireGauge-v$VERSION-linux-x86_64.AppImage"
windows="WireGauge-v$VERSION-windows-x86_64-setup.exe"
files=("dist/$linux" "dist/$windows" "dist/SHA256SUMS")
tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
if gh release view "$TAG" --json assets,isDraft,isPrerelease,tagName > "$tmp/release.json" 2>/dev/null; then
  visibility="$(python "$verify" "$VERSION" --release-json "$tmp/release.json" --visibility)"
  if [[ "$visibility" == public ]]; then
    # A repeat build may differ from the already published, verified package.
    # Verify the existing release itself; do not replace it or claim that a
    # rebuild is bit-for-bit identical.
    mkdir "$tmp/published"
    gh release download "$TAG" --dir "$tmp/published" \
      --pattern "$linux" --pattern "$windows" --pattern SHA256SUMS
    python "$verify" "$VERSION" --directory "$tmp/published" \
      --release-json "$tmp/release.json" --state public
    echo 'Release already public and its published assets passed integrity checks; no assets changed.'
    exit 0
  fi
  # Do not overwrite assets on an existing draft either.
  gh release upload "$TAG" "${files[@]}"
else
  printf 'Native Linux (AppImage) and Windows (current-user NSIS) x86_64 packages.\n\nSHA-256 checksums are included for integrity; these files are not code-signed and do not enable automatic trusted updates.\n' > "$tmp/notes.txt"
  gh release create "$TAG" --draft --verify-tag --title "WireGauge $TAG" \
    --notes-file "$tmp/notes.txt" "${files[@]}"
fi

# Only make the release visible after GitHub confirms the expected three
# uploaded assets match the verified local artifacts.
gh release view "$TAG" --json assets,isDraft,isPrerelease,tagName > "$tmp/release.json"
python "$verify" "$VERSION" --directory dist --release-json "$tmp/release.json" --state draft
gh release edit "$TAG" --draft=false
