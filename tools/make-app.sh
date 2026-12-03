#!/usr/bin/env bash
# Build OxIDE.app and a DMG for macOS (D-375): Apple Silicon, macOS 14+,
# signed with the keychain's Developer ID Application certificate,
# notarized and stapled.
#
#   tools/make-app.sh [--build N] [--no-notarize]
#
# - The version is the workspace's (Cargo.toml); --build sets
#   CFBundleVersion (default 1).
# - Notarization uses the keychain profile `oxide-notary` (made once with
#   `xcrun notarytool store-credentials oxide-notary`); OXIDE_NOTARY_PROFILE
#   names another.
# - OXIDE_SIGN_ID chooses the signing identity (default: the keychain's
#   first "Developer ID Application").
# - Output: dist/OxIDE.app and dist/OxIDE-<version>.dmg.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT=$(pwd)
BUILD=1
NOTARIZE=1
while [ $# -gt 0 ]; do
    case "$1" in
        --build) BUILD="$2"; shift 2 ;;
        --no-notarize) NOTARIZE=0; shift ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
PROFILE=${OXIDE_NOTARY_PROFILE:-oxide-notary}
SIGN_ID=${OXIDE_SIGN_ID:-$(security find-identity -v -p codesigning \
    | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -1)}
if [ -z "$SIGN_ID" ]; then
    echo "No Developer ID Application certificate in the keychain" >&2
    exit 1
fi

DIST="$ROOT/dist"
APP="$DIST/OxIDE.app"
DMG="$DIST/OxIDE-$VERSION.dmg"
step() { printf '\n== %s\n' "$*"; }

step "Building $VERSION ($BUILD) for Apple Silicon, macOS 14+"
# Its own target folder: a deployment target rebuilds C dependencies, and
# shouldn't churn the development build.
MACOSX_DEPLOYMENT_TARGET=14.0 CARGO_TARGET_DIR="$ROOT/target/app" \
    cargo build --release -p oxide-app --target aarch64-apple-darwin
BIN="$ROOT/target/app/aarch64-apple-darwin/release/oxide"

step "Compiling the icon"
ICON_OUT=$(mktemp -d)
xcrun actool "$ROOT/packaging/macos/OxideLogo.icon" --compile "$ICON_OUT" \
    --platform macosx --minimum-deployment-target 14.0 --app-icon OxideLogo \
    --output-partial-info-plist "$ICON_OUT/partial.plist" >/dev/null

step "Assembling $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/oxide"
# Symbols out of the shipped binary (line tables stay in target/app).
strip -S -x "$APP/Contents/MacOS/oxide"
cp "$ICON_OUT/Assets.car" "$ICON_OUT/OxideLogo.icns" "$APP/Contents/Resources/"
sed -e "s/@VERSION@/$VERSION/" -e "s/@BUILD@/$BUILD/" packaging/macos/Info.plist \
    > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist" >/dev/null
rm -rf "$ICON_OUT"

step "Signing with $SIGN_ID"
codesign --force --options runtime --timestamp \
    --entitlements packaging/macos/OxIDE.entitlements --sign "$SIGN_ID" "$APP"
codesign --verify --strict --verbose=2 "$APP"

notarize() {
    step "Notarizing $(basename "$1")"
    xcrun notarytool submit "$1" --keychain-profile "$PROFILE" --wait
}

if [ "$NOTARIZE" = 1 ]; then
    ZIP="$DIST/OxIDE-notarize.zip"
    ditto -c -k --keepParent "$APP" "$ZIP"
    notarize "$ZIP"
    rm -f "$ZIP"
    xcrun stapler staple "$APP"
fi

step "Making $DMG"
STAGE=$(mktemp -d)
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
cp packaging/macos/README-alpha.txt "$STAGE/Read Me.txt"
rm -f "$DMG"
hdiutil create -volname "OxIDE $VERSION" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
rm -rf "$STAGE"
codesign --force --timestamp --sign "$SIGN_ID" "$DMG"
if [ "$NOTARIZE" = 1 ]; then
    notarize "$DMG"
    xcrun stapler staple "$DMG"
fi

step "Checking with Gatekeeper"
spctl --assess --type execute --verbose=2 "$APP" || true
spctl --assess --type open --context context:primary-signature --verbose=2 "$DMG" || true
ls -lh "$DMG"
