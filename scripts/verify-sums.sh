#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?usage: verify-sums.sh <vX.Y.Z> <owner/repo>}"
REPO="${2:?usage: verify-sums.sh <vX.Y.Z> <owner/repo>}"
BASE_URL="${SUMS_BASE_URL:-https://github.com/${REPO}/releases/download/${VERSION}}"
WORKDIR="${SUMS_WORKDIR:-.}"
PUBKEY_HEX="${SUMS_PUBKEY_HEX:-96431ca35a95094eead0cbddc28ca8bab585c30d924a1da9168ebe224b41b5fc}"

cd "$WORKDIR"
curl -fsSL --retry 3 "$BASE_URL/SHA256SUMS" -o SHA256SUMS
curl -fsSL --retry 3 "$BASE_URL/SHA256SUMS.sig" -o SHA256SUMS.sig

printf '302a300506032b6570032100' | xxd -r -p > /tmp/pub.der
printf '%s' "$PUBKEY_HEX" | xxd -r -p >> /tmp/pub.der
openssl pkey -pubin -inform DER -in /tmp/pub.der -out /tmp/pub.pem
openssl enc -base64 -d -A -in SHA256SUMS.sig -out /tmp/sig.raw
openssl pkeyutl -verify -rawin -pubin -inkey /tmp/pub.pem -in SHA256SUMS -sigfile /tmp/sig.raw \
  || { echo "::error::SHA256SUMS signature verification failed."; exit 1; }
grep -Fxq "# release $VERSION" SHA256SUMS \
  || { echo "::error::Signed checksums are not bound to $VERSION."; exit 1; }

extract_sha() {
  awk -v asset="$1" '$2 == asset {print $1}' SHA256SUMS
}

macos_sha=$(extract_sha "MovieBox_macOS_Universal.tar.gz")
linux_x64_sha=$(extract_sha "MovieBox_Linux_x64.tar.gz")
linux_arm64_sha=$(extract_sha "MovieBox_Linux_arm64.tar.gz")
windows_x64_sha=$(extract_sha "MovieBox_Windows_x64.zip")
windows_arm64_sha=$(extract_sha "MovieBox_Windows_arm64.zip")

for sha in "$macos_sha" "$linux_x64_sha" "$linux_arm64_sha" "$windows_x64_sha" "$windows_arm64_sha"; do
  if [[ ! "$sha" =~ ^[0-9a-fA-F]{64}$ ]]; then
    echo "::error::Invalid or missing SHA256 checksum in release manifest: $sha"
    exit 1
  fi
done

if [ -n "${GITHUB_OUTPUT:-}" ]; then
  {
    echo "macos_sha=$macos_sha"
    echo "linux_x64_sha=$linux_x64_sha"
    echo "linux_arm64_sha=$linux_arm64_sha"
    echo "windows_x64_sha=$windows_x64_sha"
    echo "windows_arm64_sha=$windows_arm64_sha"
  } >> "$GITHUB_OUTPUT"
fi
echo "Verified SHA256SUMS for $VERSION (signature + version binding + 5 asset hashes)."
