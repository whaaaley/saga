#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

# Builds the release archive on Debian 12, since a binary runs only where the C library is as new as the one it was
# built with, then starts both binaries on a clean Debian 12 and Debian stable, each holding only the libraries the
# README names, so an archive that cannot start there is never uploaded.
# CONTAINER names the program that runs the containers, docker when unset.

: "${SAGA_VERSION:?SAGA_VERSION must name the release tag}"
container=${CONTAINER:-docker}

"$container" run --rm --env SAGA_VERSION --volume "$PWD:/saga" --workdir /saga debian:12 bash -euc '
  apt-get update -qq
  apt-get install -qq -y build-essential ca-certificates curl pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev libfontconfig1-dev libfreetype6-dev libvulkan-dev > /dev/null
  curl --proto =https --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
  . "$HOME/.cargo/env"
  scripts/ci/build-archive.sh saga-linux-x86_64'

for release in debian:12-slim debian:stable-slim; do
  "$container" run --rm --env SAGA_VERSION --volume "$PWD/saga-linux-x86_64.tar.gz:/saga.tar.gz:ro" "$release" bash -euc '
    apt-get update -qq
    apt-get install -qq -y libxcb1 libxcb-xkb1 libxkbcommon0 libxkbcommon-x11-0 > /dev/null
    mkdir /unpacked
    tar -xzf /saga.tar.gz -C /unpacked
    for binary in saga saga-window; do
      printed=$("/unpacked/$binary" --version)
      if [ "$printed" != "$binary $SAGA_VERSION" ]; then
        echo "$binary --version printed $printed, not $binary $SAGA_VERSION" >&2
        exit 1
      fi
    done'
  echo "saga and saga-window start on a clean $release"
done
