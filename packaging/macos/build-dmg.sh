#!/usr/bin/env bash
# Build the .app bundle and an unsigned DMG. Run on macOS from the repo root.
# Usage: packaging/macos/build-dmg.sh [target-triple]   (default: host)
set -euo pipefail
# Branding: keep in sync with src/brand.rs.
NAME="QR-Bridge"; APP_ID="io.github.danonektm.QRBridge"; BIN_NAME="qr-bridge"
TARGET="${1:-}"
VERSION="$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"]==sys.argv[1]))' "$BIN_NAME")"
if [[ -n "$TARGET" ]]; then
  cargo build --release --locked --target "$TARGET" -p "$BIN_NAME"
  BIN="target/$TARGET/release/$BIN_NAME"; ARCH="${TARGET%%-*}"
else
  cargo build --release --locked -p "$BIN_NAME"
  BIN="target/release/$BIN_NAME"; ARCH="$(uname -m)"
fi
OUT="target/dmg"; APP="$OUT/$NAME.app"
rm -rf "$OUT"; mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/$BIN_NAME"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@NAME@/$NAME/g" -e "s/@APP_ID@/$APP_ID/g" -e "s/@BIN@/$BIN_NAME/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
cp LICENSE README.md "$APP/Contents/Resources/"
cp packaging/macos/icon.icns "$APP/Contents/Resources/icon.icns"
# Ad-hoc signature so Gatekeeper accepts the bundle structure; not a Developer ID signature.
codesign --force --deep --sign - "$APP"
ln -s /Applications "$OUT/Applications"
DMG="target/$NAME-$VERSION-macos-$ARCH.dmg"
rm -f "$DMG"
hdiutil create -volname "$NAME" -srcfolder "$OUT" -ov -format UDZO "$DMG"
echo "$DMG"
