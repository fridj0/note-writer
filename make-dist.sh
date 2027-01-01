#!/usr/bin/env bash
# Build nw as one file that runs on any 64-bit PC, and collect what the laptop needs.
set -euo pipefail
cd "$(dirname "$0")"
target=x86_64-unknown-linux-musl
# Without this, the program would contain the path of your home folder.
export RUSTFLAGS="--remap-path-prefix=$HOME=/build --remap-path-prefix=$PWD=/build/nw"
cargo build --release --target "$target" --target-dir target
rm -rf dist
mkdir -p dist/boot dist/extras
cp "target/$target/release/nw" install.sh README.md LICENSE dist/
cp boot/* dist/boot/
cp -r extras/* dist/extras/
cp assets/fonts/OFL.txt dist/FONT-LICENCE.txt
echo "Ready in dist/"
