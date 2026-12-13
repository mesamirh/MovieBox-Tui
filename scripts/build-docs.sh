#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
cp CHANGELOG.md docs/changelog.md
cp CONTRIBUTING.md docs/contributing.md
mdbook build "$@"
