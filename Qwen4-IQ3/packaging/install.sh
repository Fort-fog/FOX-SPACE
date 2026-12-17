#!/bin/sh
# FOX SPACE installer.
#
#   ./install.sh                 install to /usr/local (run as root)
#   ./install.sh --user          install to ~/.local (no root needed)
#   PREFIX=/opt/fox ./install.sh custom prefix
#
# Works both from a dist tarball (bin/ + assets/ next to this script)
# and from the source tree (target/release + gui/assets).
set -eu

SRC=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
ROOT=$(CDPATH= cd -- "$SRC/.." 2>/dev/null && pwd || echo "$SRC")

USER_MODE=0
[ "${1:-}" = "--user" ] && USER_MODE=1
PREFIX=${PREFIX:-}
if [ -z "$PREFIX" ]; then
    if [ "$USER_MODE" = 1 ]; then PREFIX="$HOME/.local"; else PREFIX=/usr/local; fi
fi

# locate binaries + icon assets
if [ -x "$SRC/bin/fox-space-gui" ]; then
    BINDIR="$SRC/bin";      ASSETDIR="$SRC/assets"
elif [ -x "$ROOT/target/release/fox-space-gui" ]; then
    BINDIR="$ROOT/target/release"; ASSETDIR="$ROOT/gui/assets"
else
    echo "error: nothing to install — build first:" >&2
    echo "       cargo build --release --workspace" >&2
    echo "       (or unpack a fox-space-*-linux-x86_64 tarball)" >&2
    exit 1
fi

# runtime check: GTK 3 must be present
if ! ldconfig -p 2>/dev/null | grep -q libgtk-3; then
    echo "warning: libgtk-3 not found in the linker cache —" >&2
    echo "         install your distro's GTK 3 package before running the GUI." >&2
fi

mkdir -p "$PREFIX/bin" "$PREFIX/share/applications"

for b in fox-space fox-space-gui; do
    install -m 0755 "$BINDIR/$b" "$PREFIX/bin/$b"
done

# icons: every size we ship + scalable
for s in 16 22 24 32 48 64 128 256 512; do
    [ -f "$ASSETDIR/fox-$s.png" ] || continue
    mkdir -p "$PREFIX/share/icons/hicolor/${s}x${s}/apps"
    install -m 0644 "$ASSETDIR/fox-$s.png" "$PREFIX/share/icons/hicolor/${s}x${s}/apps/fox-space.png"
done
if [ -f "$ASSETDIR/fox.svg" ]; then
    mkdir -p "$PREFIX/share/icons/hicolor/scalable/apps"
    install -m 0644 "$ASSETDIR/fox.svg" "$PREFIX/share/icons/hicolor/scalable/apps/fox-space.svg"
fi

cat > "$PREFIX/share/applications/fox-space.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=FOX SPACE
GenericName=Disk usage analyzer
Comment=Duplicate finder & disk usage analyzer
Exec=fox-space-gui
Icon=fox-space
Terminal=false
Categories=Utility;Filesystem;Archiving;
Keywords=disk;space;duplicate;cleaner;usage;analyzer;
StartupWMClass=fox-space-gui
DESKTOP

# refresh caches when the tooling exists
command -v update-desktop-database >/dev/null 2>&1 && \
    update-desktop-database "$PREFIX/share/applications" 2>/dev/null || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && \
    gtk-update-icon-cache -q "$PREFIX/share/icons/hicolor" 2>/dev/null || true

echo "FOX SPACE installed to $PREFIX"
echo "  console : $PREFIX/bin/fox-space"
echo "  GUI     : $PREFIX/bin/fox-space-gui"
[ "$USER_MODE" = 1 ] && echo "note: make sure $PREFIX/bin is on your PATH" || true
