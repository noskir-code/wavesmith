#!/usr/bin/env bash
# Builds Wavesmith.app (and a zip of it) from a release binary. Run on macOS.
#
#   packaging/macos/build-app.sh [binary] [output-dir] [arch-label]
#
# defaults: target/release/wavesmith -> dist/, arch label from `uname -m`
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BIN="${1:-$ROOT/target/release/wavesmith}"
OUT="${2:-$ROOT/dist}"
ARCH="${3:-$(uname -m)}"
VERSION="$(sed -n 's/^Version *= *//p' "$ROOT/assets/about.ini" | head -1)"
VERSION="${VERSION:-0.1.0}"
# file-name form ("BETA 1.72" -> "beta-1.72") and the numeric form macOS requires ("1.72")
SLUG="$(printf '%s' "$VERSION" | tr '[:upper:]' '[:lower:]' | sed -E 's/[^a-z0-9.]+/-/g; s/^-//; s/-$//')"
NUMERIC="$(printf '%s' "$VERSION" | grep -oE '[0-9]+(\.[0-9]+)*' | head -1)"
NUMERIC="${NUMERIC:-0.1.0}"

[ -x "$BIN" ] || { echo "binary not found: $BIN (run cargo build --release)" >&2; exit 1; }
mkdir -p "$OUT"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
APP="$WORK/Wavesmith.app"

mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/wavesmith"
strip -x "$APP/Contents/MacOS/wavesmith" 2>/dev/null || true

# icon: .iconset -> .icns
ICONSET="$WORK/wavesmith.iconset"
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
    cp "$ROOT/assets/icons/wavesmith-$s.png" "$ICONSET/icon_${s}x${s}.png"
    d=$((s * 2))
    if [ -f "$ROOT/assets/icons/wavesmith-$d.png" ]; then
        cp "$ROOT/assets/icons/wavesmith-$d.png" "$ICONSET/icon_${s}x${s}@2x.png"
    fi
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/wavesmith.icns"

# project file (.wsp) icon
FILESET="$WORK/wavesmith-project.iconset"
mkdir -p "$FILESET"
for s in 16 32 128 256 512; do
    cp "$ROOT/assets/file-icons/wavesmith-file-$s.png" "$FILESET/icon_${s}x${s}.png"
    d=$((s * 2))
    if [ -f "$ROOT/assets/file-icons/wavesmith-file-$d.png" ]; then
        cp "$ROOT/assets/file-icons/wavesmith-file-$d.png" "$FILESET/icon_${s}x${s}@2x.png"
    fi
done
iconutil -c icns "$FILESET" -o "$APP/Contents/Resources/wavesmith-project.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Wavesmith</string>
    <key>CFBundleDisplayName</key><string>Wavesmith</string>
    <key>CFBundleIdentifier</key><string>app.wavesmith.Wavesmith</string>
    <key>CFBundleExecutable</key><string>wavesmith</string>
    <key>CFBundleIconFile</key><string>wavesmith</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$NUMERIC</string>
    <key>CFBundleVersion</key><string>$NUMERIC</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSMicrophoneUsageDescription</key>
    <string>Wavesmith records audio from your microphone or audio interface.</string>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key><string>Wavesmith Project</string>
            <key>CFBundleTypeRole</key><string>Editor</string>
            <key>LSHandlerRank</key><string>Owner</string>
            <key>CFBundleTypeIconFile</key><string>wavesmith-project</string>
            <key>LSItemContentTypes</key><array><string>app.wavesmith.project</string></array>
        </dict>
    </array>
    <key>UTExportedTypeDeclarations</key>
    <array>
        <dict>
            <key>UTTypeIdentifier</key><string>app.wavesmith.project</string>
            <key>UTTypeDescription</key><string>Wavesmith Project</string>
            <key>UTTypeIconFile</key><string>wavesmith-project</string>
            <key>UTTypeConformsTo</key><array><string>public.data</string><string>public.json</string></array>
            <key>UTTypeTagSpecification</key>
            <dict>
                <key>public.filename-extension</key><array><string>wsp</string></array>
            </dict>
        </dict>
    </array>
</dict>
</plist>
PLIST

# ad-hoc signature so Apple Silicon runs it (not notarized)
codesign --force --deep --sign - "$APP" 2>/dev/null || true

ZIP="$OUT/Wavesmith-$SLUG-macos-$ARCH.zip"
ditto -c -k --sequesterRsrc --keepParent "$APP" "$ZIP"
echo "built $ZIP"
