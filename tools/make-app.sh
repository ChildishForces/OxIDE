#!/usr/bin/env bash
# Build OxIDE.app and a DMG for macOS (D-375): Apple Silicon, macOS 14+,
# signed with the keychain's Developer ID Application certificate,
# notarized and stapled.
#
#   tools/make-app.sh [--build N] [--no-notarize] [STEP...]
#
# - With no STEP, every step in order. A STEP runs just that one; OxIDE's
#   "OxIDE.app" build pipelines (.oxide/run.toml) run them one at a time,
#   each a step in the Build window (D-1057). The steps, in order:
#     build         cargo build for Apple Silicon, macOS 14+
#     icon          compile the icon (target/app/icon)
#     assemble      put dist/OxIDE.app together (with LICENSE, NOTICE,
#                   the About panel's credits, and THIRD-PARTY-NOTICES.txt,
#                   written then by tools/third-party-notices.sh)
#     sign          sign it with the Developer ID certificate
#     notarize-app  notarize it and staple the ticket
#     dmg           make dist/OxIDE-<version>.dmg and sign it
#     notarize-dmg  notarize the DMG and staple the ticket
#     check         ask Gatekeeper about both
# - The version is the workspace's (Cargo.toml); --build sets
#   CFBundleVersion (default 1).
# - --no-notarize leaves out notarize-app and notarize-dmg when running
#   every step.
# - Notarization uses the keychain profile `oxide-notary` (made once with
#   `xcrun notarytool store-credentials oxide-notary`); OXIDE_NOTARY_PROFILE
#   names another, and OXIDE_NOTARY_KEYCHAIN the keychain that holds it (CI's,
#   .github/workflows/macos-dmg.yml; default: the default keychain).
# - OXIDE_SIGN_ID chooses the signing identity (default: the keychain's
#   first "Developer ID Application").
# - Output: dist/OxIDE.app and dist/OxIDE-<version>.dmg.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT=$(pwd)
BUILD=1
NOTARIZE=1
STEPS=()
while [ $# -gt 0 ]; do
    case "$1" in
        --build) BUILD="$2"; shift 2 ;;
        --no-notarize) NOTARIZE=0; shift ;;
        build|icon|assemble|sign|notarize-app|dmg|notarize-dmg|check)
            STEPS+=("$1"); shift ;;
        *) echo "unknown option or step: $1" >&2; exit 2 ;;
    esac
done
if [ ${#STEPS[@]} -eq 0 ]; then
    STEPS=(build icon assemble sign)
    [ "$NOTARIZE" = 1 ] && STEPS+=(notarize-app)
    STEPS+=(dmg)
    [ "$NOTARIZE" = 1 ] && STEPS+=(notarize-dmg)
    STEPS+=(check)
fi

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
PROFILE=${OXIDE_NOTARY_PROFILE:-oxide-notary}
DIST="$ROOT/dist"
APP="$DIST/OxIDE.app"
DMG="$DIST/OxIDE-$VERSION.dmg"
# Its own target folder: a deployment target rebuilds C dependencies, and
# shouldn't churn the development build.
TARGET="$ROOT/target/app"
BIN="$TARGET/aarch64-apple-darwin/release/oxide"
ICON_OUT="$TARGET/icon"
step() { printf '\n== %s\n' "$*"; }

# The signing identity, looked up when a step needs it.
sign_id() {
    local id=${OXIDE_SIGN_ID:-$(security find-identity -v -p codesigning \
        | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -1)}
    if [ -z "$id" ]; then
        echo "No Developer ID Application certificate in the keychain" >&2
        exit 1
    fi
    printf '%s' "$id"
}

need() {
    if [ ! -e "$1" ]; then
        echo "$1 isn't there: run the $2 step first" >&2
        exit 1
    fi
}

notarize() {
    step "Notarizing $(basename "$1")"
    local keychain=()
    if [ -n "${OXIDE_NOTARY_KEYCHAIN:-}" ]; then keychain=(--keychain "$OXIDE_NOTARY_KEYCHAIN"); fi
    xcrun notarytool submit "$1" --keychain-profile "$PROFILE" ${keychain[@]+"${keychain[@]}"} --wait
}

do_build() {
    step "Building $VERSION ($BUILD) for Apple Silicon, macOS 14+"
    MACOSX_DEPLOYMENT_TARGET=14.0 CARGO_TARGET_DIR="$TARGET" \
        cargo build --release -p oxide-app --target aarch64-apple-darwin
}

do_icon() {
    step "Compiling the icon"
    rm -rf "$ICON_OUT"
    mkdir -p "$ICON_OUT"
    xcrun actool "$ROOT/packaging/macos/OxideLogo.icon" --compile "$ICON_OUT" \
        --platform macosx --minimum-deployment-target 14.0 --app-icon OxideLogo \
        --output-partial-info-plist "$ICON_OUT/partial.plist" >/dev/null
}

do_assemble() {
    need "$BIN" build
    need "$ICON_OUT/Assets.car" icon
    step "Assembling $APP"
    rm -rf "$APP"
    mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
    cp "$BIN" "$APP/Contents/MacOS/oxide"
    # Symbols out of the shipped binary (line tables stay in target/app).
    strip -S -x "$APP/Contents/MacOS/oxide"
    cp "$ICON_OUT/Assets.car" "$ICON_OUT/OxideLogo.icns" "$APP/Contents/Resources/"
    # The license, its notice and third-party notices, and the About
    # panel's credits that point at them (D-1102).
    cp LICENSE NOTICE packaging/macos/Credits.rtf "$APP/Contents/Resources/"
    tools/third-party-notices.sh "$APP/Contents/Resources/THIRD-PARTY-NOTICES.txt"
    sed -e "s/@VERSION@/$VERSION/" -e "s/@BUILD@/$BUILD/" packaging/macos/Info.plist \
        > "$APP/Contents/Info.plist"
    plutil -lint "$APP/Contents/Info.plist" >/dev/null
}

do_sign() {
    need "$APP" assemble
    local id
    id=$(sign_id)
    step "Signing with $id"
    codesign --force --options runtime --timestamp \
        --entitlements packaging/macos/OxIDE.entitlements --sign "$id" "$APP"
    codesign --verify --strict --verbose=2 "$APP"
}

do_notarize_app() {
    need "$APP" assemble
    local zip="$DIST/OxIDE-notarize.zip"
    ditto -c -k --keepParent "$APP" "$zip"
    notarize "$zip"
    rm -f "$zip"
    xcrun stapler staple "$APP"
}

do_dmg() {
    need "$APP" assemble
    local id stage
    id=$(sign_id)
    step "Making $DMG"
    stage=$(mktemp -d)
    cp -R "$APP" "$stage/"
    ln -s /Applications "$stage/Applications"
    cp packaging/macos/README-alpha.txt "$stage/Read Me.txt"
    cp LICENSE "$stage/License.txt"
    rm -f "$DMG"
    # hdiutil now and then fails with "Resource busy" (on CI's runners most):
    # try again.
    local try
    for try in 1 2 3; do
        if hdiutil create -volname "OxIDE $VERSION" -srcfolder "$stage" -ov -format UDZO "$DMG" >/dev/null; then
            break
        fi
        if [ "$try" = 3 ]; then rm -rf "$stage"; exit 1; fi
        echo "hdiutil failed; trying again" >&2
        sleep 10
    done
    rm -rf "$stage"
    codesign --force --timestamp --sign "$id" "$DMG"
}

do_notarize_dmg() {
    need "$DMG" dmg
    notarize "$DMG"
    xcrun stapler staple "$DMG"
}

do_check() {
    step "Checking with Gatekeeper"
    spctl --assess --type execute --verbose=2 "$APP" || true
    if [ -e "$DMG" ]; then
        spctl --assess --type open --context context:primary-signature --verbose=2 "$DMG" || true
        ls -lh "$DMG"
    fi
}

for s in "${STEPS[@]}"; do
    case "$s" in
        build) do_build ;;
        icon) do_icon ;;
        assemble) do_assemble ;;
        sign) do_sign ;;
        notarize-app) do_notarize_app ;;
        dmg) do_dmg ;;
        notarize-dmg) do_notarize_dmg ;;
        check) do_check ;;
    esac
done
