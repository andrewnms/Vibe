#!/bin/zsh
# Build dist/kkode.app. It doesn't install anything: copy it to Applications yourself.
# usage: packaging/bundle.sh
set -euo pipefail
cd "${0:A:h}/.."

cargo build --release --config 'profile.release.lto="fat"'

APP=dist/kkode.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/kkode "$APP/Contents/MacOS/kkode"
xcrun strip -x "$APP/Contents/MacOS/kkode"

cp packaging/AppIcon.icns "$APP/Contents/Resources/kkode.icns"

VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>kkode</string>
  <key>CFBundleDisplayName</key><string>kkode</string>
  <key>CFBundleIdentifier</key><string>dev.kkode.app</string>
  <key>CFBundleExecutable</key><string>kkode</string>
  <key>CFBundleIconFile</key><string>kkode</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSPrincipalClass</key><string>NSApplication</string>
</dict>
</plist>
PLIST

codesign --force --deep --sign - "$APP"
echo "built $APP"
