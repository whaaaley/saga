#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

# Builds both binaries and packs them with every license they carry, since the window embeds Inter and Phosphor's
# icons, whose licenses must travel with each copy.

# saga update reads the tag and repository compiled in, so only a release build can update itself.
env SAGA_RELEASE_TAG="${SAGA_RELEASE_TAG:?}" SAGA_RELEASE_REPOSITORY="${GITHUB_REPOSITORY:?}" cargo build --release --workspace
staging=$(mktemp -d)
cp target/release/saga target/release/saga-window "$staging/"
cp LICENSE "$staging/LICENSE"
cp assets/fonts/OFL.txt "$staging/OFL.txt"
cp assets/fonts/JetBrainsMono-OFL.txt "$staging/JetBrainsMono-OFL.txt"
cp assets/icons/LICENSE "$staging/PHOSPHOR-LICENSE"
tar -czf saga-linux-x86_64.tar.gz -C "$staging" saga saga-window LICENSE OFL.txt JetBrainsMono-OFL.txt PHOSPHOR-LICENSE
