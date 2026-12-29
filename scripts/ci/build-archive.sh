#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

# Builds both binaries, checks the version each prints and packs them.
# usage: scripts/ci/build-archive.sh <name>, which writes <name>.tar.gz
name=${1:?the archive needs a name}

# SAGA_VERSION is the tag the release made, which both binaries print for --version; a build without it is no release.
: "${SAGA_VERSION:?SAGA_VERSION must name the release tag}"
export SAGA_VERSION
# The two programs by name, since the workspace also holds the component preview, which no release ships.
cargo build --release --locked --bin saga --bin saga-window
for binary in saga saga-window; do
  printed=$("target/release/$binary" --version)
  if [ "$printed" != "$binary $SAGA_VERSION" ]; then
    echo "$binary --version printed '$printed', not '$binary $SAGA_VERSION'" >&2
    exit 1
  fi
done
scripts/ci/pack.sh "$name" target/release
