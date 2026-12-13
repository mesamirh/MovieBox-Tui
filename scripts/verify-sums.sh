#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?usage: verify-sums.sh <vX.Y.Z> <owner/repo>}"
REPO="${2:?usage: verify-sums.sh <vX.Y.Z> <owner/repo>}"
BASE_URL="${SUMS_BASE_URL:-https://github.com/${REPO}/releases/download/${VERSION}}"
WORKDIR="${SUMS_WORKDIR:-.}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PUBKEY="${SUMS_PUBKEY:-$SCRIPT_DIR/../dist/pubkey.pem}"

cd "$WORKDIR"
curl -fsSL --retry 3 "$BASE_URL/SHA256SUMS" -o SHA256SUMS
curl -fsSL --retry 3 "$BASE_URL/SHA256SUMS.sig" -o SHA256SUMS.sig

SIG_RAW=$(mktemp)
trap 'rm -f "$SIG_RAW"' EXIT
openssl enc -base64 -d -A -in SHA256SUMS.sig -out "$SIG_RAW"
openssl pkeyutl -verify -rawin -pubin -inkey "$PUBKEY" -in SHA256SUMS -sigfile "$SIG_RAW" \
  || { echo "::error::SHA256SUMS signature verification failed."; exit 1; }
grep -Fxq "# release $VERSION" SHA256SUMS \
  || { echo "::error::Signed checksums are not bound to $VERSION."; exit 1; }

extract_sha() {
  awk -v asset="$1" '$2 == asset {print $1}' SHA256SUMS
}

ASSETS="$(python3 "$SCRIPT_DIR/dist.py" list-assets)"
for asset in $ASSETS; do
  sha="$(extract_sha "$asset")"
  if [[ ! "$sha" =~ ^[0-9a-fA-F]{64}$ ]]; then
    echo "::error::Invalid or missing SHA256 checksum in release manifest for $asset: $sha"
    exit 1
  fi
done

macos_arm64_sha=$(extract_sha "MovieBox_macOS_arm64.tar.gz")
macos_x64_sha=$(extract_sha "MovieBox_macOS_x64.tar.gz")
linux_x64_sha=$(extract_sha "MovieBox_Linux_x64.tar.gz")
linux_arm64_sha=$(extract_sha "MovieBox_Linux_arm64.tar.gz")
linux_armv7_sha=$(extract_sha "MovieBox_Linux_armv7.tar.gz")
windows_x64_sha=$(extract_sha "MovieBox_Windows_x64.zip")
windows_arm64_sha=$(extract_sha "MovieBox_Windows_arm64.zip")

if [ -n "${GITHUB_OUTPUT:-}" ]; then
  {
    echo "macos_arm64_sha=$macos_arm64_sha"
    echo "macos_x64_sha=$macos_x64_sha"
    echo "linux_x64_sha=$linux_x64_sha"
    echo "linux_arm64_sha=$linux_arm64_sha"
    echo "linux_armv7_sha=$linux_armv7_sha"
    echo "windows_x64_sha=$windows_x64_sha"
    echo "windows_arm64_sha=$windows_arm64_sha"
  } >> "$GITHUB_OUTPUT"
fi
echo "Verified SHA256SUMS for $VERSION (signature + version binding + asset hashes)."
