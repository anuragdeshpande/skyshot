#!/bin/sh
# Builds Skyshot.app (in target/) from the release build.
#   sh mac/bundle.sh            builds and packs the app
# Without an Apple Developer ID the app runs on this Mac; on another Mac it has to be allowed
# by hand the first time (right-click, Open).
set -e
cd "$(dirname "$0")/.."
cargo build --release
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
APP=target/Skyshot.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/skyshot "$APP/Contents/MacOS/Skyshot"

# The icon: the feather, drawn by the program itself at every size the Finder asks for.
SET=target/Skyshot.iconset
rm -rf "$SET"
target/release/skyshot --make-iconset "$SET"
iconutil -c icns "$SET" -o "$APP/Contents/Resources/Skyshot.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Skyshot</string>
    <key>CFBundleDisplayName</key><string>Skyshot</string>
    <key>CFBundleIdentifier</key><string>com.zoranmod.skyshot</string>
    <key>CFBundleExecutable</key><string>Skyshot</string>
    <key>CFBundleIconFile</key><string>Skyshot</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>LSMinimumSystemVersion</key><string>26.0</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSLocalNetworkUsageDescription</key><string>Skyshot finds your other computers on this network to share the clipboard and screenshots with them, when you turn sharing on.</string>
    <key>NSMicrophoneUsageDescription</key><string>Skyshot records your voice into a recording when you turn on Microphone in recordings in Settings.</string>
    <key>NSHumanReadableCopyright</key><string>GPL-3.0-or-later</string>
</dict>
</plist>
PLIST

# Signed with this Mac's own certificate when it has one ("Skyshot Local Signing" in the
# keychain), so macOS keeps the permissions it gave across rebuilds; otherwise ad hoc.
SIGN="${SKYSHOT_SIGN:-}"
if [ -z "$SIGN" ]; then
    if security find-identity -p codesigning | grep -q "Skyshot Local Signing"; then
        SIGN="Skyshot Local Signing"
    else
        SIGN="-"
    fi
fi
codesign --force --sign "$SIGN" "$APP"
echo "Built $APP ($VERSION)"
