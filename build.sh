#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds Raskladka.app and installs it to ~/Applications.
#   ./build.sh            build + install
#   ./build.sh --test     build + run the self-test only
#   ./build.sh --release  universal build (Apple silicon + Intel): build/Raskladka-macos.dmg and .zip
set -euo pipefail
cd "$(dirname "$0")"

APP=build/Raskladka.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp Info.plist "$APP/Contents/Info.plist"
# A release build takes its version from the tag (CI sets RASKLADKA_VERSION): the update
# check compares it with the latest release.
if [[ -n "${RASKLADKA_VERSION:-}" ]]; then
  plutil -replace CFBundleShortVersionString -string "$RASKLADKA_VERSION" "$APP/Contents/Info.plist"
fi
cp AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
cp vendor/eyo/safe.txt "$APP/Contents/Resources/yo-safe.txt"
cp vendor/eyo/LICENSE "$APP/Contents/Resources/yo-LICENSE.txt"
cp LICENSE "$APP/Contents/Resources/LICENSE.txt"
# Built-in sounds, and the English and Russian dictionaries for changes while typing.
cp sounds/*.wav "$APP/Contents/Resources/"
for d in en_US ru_RU; do
  cp "cross/vendor/hunspell/$d/$d.aff" "cross/vendor/hunspell/$d/$d.dic" "$APP/Contents/Resources/"
  cp "cross/vendor/hunspell/$d/LICENSE" "$APP/Contents/Resources/$d-LICENSE.txt"
done

SWIFT=(swiftc -O -swift-version 5 Sources/*.swift
  -framework Cocoa -framework Carbon -framework ServiceManagement -framework SwiftUI)
if [[ "${1:-}" == "--release" ]]; then
  "${SWIFT[@]}" -target arm64-apple-macos13 -o build/Raskladka-arm64
  "${SWIFT[@]}" -target x86_64-apple-macos13 -o build/Raskladka-x86_64
  lipo -create build/Raskladka-arm64 build/Raskladka-x86_64 -output "$APP/Contents/MacOS/Raskladka"
  rm build/Raskladka-arm64 build/Raskladka-x86_64
else
  "${SWIFT[@]}" -o "$APP/Contents/MacOS/Raskladka"
fi

# Sign with a real identity if one exists (keeps the Accessibility grant across
# rebuilds); otherwise ad-hoc (the grant must be renewed after each rebuild).
IDENTITY=$(security find-identity -v -p codesigning 2>/dev/null | awk -F'"' '/Apple Development|Developer ID|Raskladka/ {print $2; exit}')
codesign --force --sign "${IDENTITY:--}" --identifier local.raskladka "$APP"
echo "Signed with: ${IDENTITY:-ad-hoc}"

if [[ "${1:-}" == "--test" ]]; then
  "$APP/Contents/MacOS/Raskladka" --selftest
  exit $?
fi

if [[ "${1:-}" == "--release" ]]; then
  rm -f build/Raskladka-macos.zip
  ditto -c -k --keepParent "$APP" build/Raskladka-macos.zip
  echo "Packed: build/Raskladka-macos.zip"
  # Disk image: the app and a link to /Applications to drag it onto.
  DMG_DIR=build/dmg
  rm -rf "$DMG_DIR" build/Raskladka-macos.dmg
  mkdir -p "$DMG_DIR"
  cp -R "$APP" "$DMG_DIR/"
  ln -s /Applications "$DMG_DIR/Applications"
  hdiutil create -quiet -volname Raskladka -srcfolder "$DMG_DIR" -fs HFS+ -format UDZO -ov build/Raskladka-macos.dmg
  rm -rf "$DMG_DIR"
  echo "Packed: build/Raskladka-macos.dmg"
  exit 0
fi

mkdir -p ~/Applications
pkill -x Raskladka 2>/dev/null || true
rm -rf ~/Applications/Raskladka.app
cp -R "$APP" ~/Applications/
echo "Installed: ~/Applications/Raskladka.app"
