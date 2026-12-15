#!/bin/sh
# Build release binaries and pack a distributable tarball under dist/.
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"

cargo build --release --workspace

V=$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')
NAME="fox-space-$V-linux-x86_64"
rm -rf "dist/$NAME" "dist/$NAME.tar.gz"
mkdir -p "dist/$NAME/bin" "dist/$NAME/assets"

cp target/release/fox-space       "dist/$NAME/bin/"
cp target/release/fox-space-gui   "dist/$NAME/bin/"
cp gui/assets/fox-*.png gui/assets/fox.svg "dist/$NAME/assets/"
cp packaging/install.sh           "dist/$NAME/install.sh"
cp README.md LICENSE              "dist/$NAME/" 2>/dev/null || cp README.md "dist/$NAME/"

tar -C dist -czf "dist/$NAME.tar.gz" "$NAME"
echo "packed: dist/$NAME.tar.gz"
