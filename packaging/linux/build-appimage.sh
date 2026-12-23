#!/usr/bin/env bash
# Builds Wavesmith-<version>-x86_64.AppImage from a release binary.
#
#   packaging/linux/build-appimage.sh [binary] [output-dir]
#
# defaults: target/release/wavesmith -> dist/
# appimagetool is downloaded (pinned version) unless $APPIMAGETOOL points to one.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BIN="${1:-$ROOT/target/release/wavesmith}"
OUT="${2:-$ROOT/dist}"
VERSION="$(sed -n 's/^Version *= *//p' "$ROOT/assets/about.ini" | head -1)"
VERSION="${VERSION:-$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)}"
# file-name form: "BETA 1.72" -> "beta-1.72"
SLUG="$(printf '%s' "$VERSION" | tr '[:upper:]' '[:lower:]' | sed 's/[^a-z0-9.]\+/-/g; s/^-//; s/-$//')"
TOOL_VERSION="1.9.1"

[ -x "$BIN" ] || { echo "binary not found: $BIN (run cargo build --release)" >&2; exit 1; }
mkdir -p "$OUT"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
APPDIR="$WORK/Wavesmith.AppDir"

# --- AppDir layout -----------------------------------------------------------
install -Dm755 "$BIN" "$APPDIR/usr/bin/wavesmith"
strip "$APPDIR/usr/bin/wavesmith" 2>/dev/null || true
for size in 16 24 32 48 64 128 256 512; do
    install -Dm644 "$ROOT/assets/icons/wavesmith-$size.png" \
        "$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps/wavesmith.png"
done
install -Dm644 "$ROOT/assets/wavesmith-app-icon.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/wavesmith.svg"
# project files (.wsp): MIME type + icon (Wavesmith also registers these itself at startup)
for size in 16 24 32 48 64 128 256 512; do
    install -Dm644 "$ROOT/assets/file-icons/wavesmith-file-$size.png" \
        "$APPDIR/usr/share/icons/hicolor/${size}x${size}/mimetypes/application-x-wavesmith-project.png"
done
install -Dm644 "$ROOT/assets/wavesmith-file-icon.svg" \
    "$APPDIR/usr/share/icons/hicolor/scalable/mimetypes/application-x-wavesmith-project.svg"
mkdir -p "$APPDIR/usr/share/mime/packages"
cat > "$APPDIR/usr/share/mime/packages/wavesmith.xml" <<'MIME'
<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-wavesmith-project">
    <comment>Wavesmith project</comment>
    <icon name="application-x-wavesmith-project"/>
    <glob pattern="*.wsp"/>
  </mime-type>
</mime-info>
MIME
cp "$ROOT/assets/icons/wavesmith-256.png" "$APPDIR/wavesmith.png"
ln -s wavesmith.png "$APPDIR/.DirIcon"

cat > "$APPDIR/wavesmith.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Wavesmith
GenericName=Digital Audio Workstation
Comment=DAW and audio recorder with VST2/VST3 hosting
Exec=wavesmith %F
Icon=wavesmith
Terminal=false
Categories=AudioVideo;Audio;Midi;Recorder;Sequencer;
MimeType=application/x-wavesmith-project;
Keywords=DAW;audio;music;recorder;MIDI;VST;
StartupWMClass=wavesmith
StartupNotify=true
X-AppImage-Version=$VERSION
DESKTOP
install -Dm644 "$APPDIR/wavesmith.desktop" "$APPDIR/usr/share/applications/wavesmith.desktop"

cat > "$APPDIR/AppRun" <<'APPRUN'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/wavesmith" "$@"
APPRUN
chmod +x "$APPDIR/AppRun"

# --- appimagetool ------------------------------------------------------------
TOOL="${APPIMAGETOOL:-}"
if [ -z "$TOOL" ]; then
    TOOL="$WORK/appimagetool"
    curl -fsSL -o "$TOOL" \
        "https://github.com/AppImage/appimagetool/releases/download/$TOOL_VERSION/appimagetool-x86_64.AppImage"
    chmod +x "$TOOL"
fi

OUTFILE="$OUT/Wavesmith-$SLUG-x86_64.AppImage"
# APPIMAGE_EXTRACT_AND_RUN: works without FUSE (containers, CI)
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$TOOL" --no-appstream "$APPDIR" "$OUTFILE"
echo "built $OUTFILE"
