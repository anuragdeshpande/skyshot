#!/bin/sh
# Builds the Mac App Store variant (cargo feature `appstore`): sandboxed, with exactly the
# entitlements in mac/appstore.entitlements (docs/MAC-APP-STORE.md).
#   sh mac/bundle-appstore.sh          a local trial: "Skyshot Store Trial.app" in
#                                      target/appstore/, its own bundle id
#                                      (com.zoranmod.skyshot.trial), so it runs beside the
#                                      normal Skyshot and never takes its permissions or
#                                      settings; signed with this Mac's own certificate
#                                      ("Skyshot Local Signing", so its permissions last
#                                      across rebuilds) or ad hoc.
# The real store build (signed for Apple, as com.zoranmod.skyshot, packed with productbuild)
# needs the owner's Apple Developer membership: not here yet.
set -e
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR=target/appstore
cargo build --release --features appstore
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
APP="target/appstore/Skyshot Store Trial.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/appstore/release/skyshot "$APP/Contents/MacOS/Skyshot"

SET=target/appstore/Skyshot.iconset
rm -rf "$SET"
target/appstore/release/skyshot --make-iconset "$SET"
iconutil -c icns "$SET" -o "$APP/Contents/Resources/Skyshot.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Skyshot Store Trial</string>
    <key>CFBundleDisplayName</key><string>Skyshot Store Trial</string>
    <key>CFBundleIdentifier</key><string>com.zoranmod.skyshot.trial</string>
    <key>CFBundleExecutable</key><string>Skyshot</string>
    <key>CFBundleIconFile</key><string>Skyshot</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
    <key>LSMinimumSystemVersion</key><string>26.0</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSLocalNetworkUsageDescription</key><string>Skyshot finds your other computers on this network to share the clipboard and screenshots with them, when you turn sharing on.</string>
    <key>NSMicrophoneUsageDescription</key><string>Skyshot records your voice into a recording when you turn on Microphone in recordings in Settings.</string>
    <key>NSHumanReadableCopyright</key><string>GPL-3.0-or-later</string>
</dict>
</plist>
PLIST

SIGN="${SKYSHOT_SIGN:-}"
if [ -z "$SIGN" ]; then
    if security find-identity -p codesigning | grep -q "Skyshot Local Signing"; then
        SIGN="Skyshot Local Signing"
    else
        SIGN="-"
    fi
fi
codesign --force --sign "$SIGN" --entitlements mac/appstore.entitlements "$APP"
echo "Built $APP ($VERSION, sandboxed)"
