#!/bin/sh
# Build the menu bar app as an ad-hoc signed bundle in app/build/.
#   ./build.sh            build only
#   ./build.sh --install  also replace /Applications/Kraken Mac.app and open it
set -eu
cd "$(dirname "$0")"

NAME="Kraken Mac"
APP="build/$NAME.app"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' ../Cargo.toml | head -n 1)

swift build -c release
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp .build/release/KrakenMac "$APP/Contents/MacOS/KrakenMac"
cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleIdentifier</key><string>io.github.kraken-mac.menubar</string>
    <key>CFBundleName</key><string>$NAME</string>
    <key>CFBundleDisplayName</key><string>$NAME</string>
    <key>CFBundleExecutable</key><string>KrakenMac</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>LSUIElement</key><true/>
    <key>NSHumanReadableCopyright</key><string>GPL-3.0-or-later</string>
</dict>
</plist>
EOF
codesign --force --sign - "$APP"
echo "built $APP ($VERSION)"

if [ "${1:-}" = "--install" ]; then
    osascript -e "quit app \"$NAME\"" 2>/dev/null || true
    rm -rf "/Applications/$NAME.app"
    cp -R "$APP" /Applications/
    open "/Applications/$NAME.app"
    echo "installed /Applications/$NAME.app"
fi
