#!/usr/bin/env bash
# Packs the release app (build/EB MCP.app, from EB_MCP_RELEASE=1 scripts/build-app.sh) for download, into build/dist:
#   EB-MCP-native-<version>.dmg        the disk image people install from, with a link to Applications
#   eb-mcp-native-macos.app.tar.gz     the app itself, as Sparkle will download it once the native app ships
# First it checks the bundle the way a release must look. With a Developer ID (APPLE_SIGNING_IDENTITY) the disk image
# is signed too, and with the notarization key (APPLE_API_KEY, APPLE_API_ISSUER, APPLE_API_KEY_PATH) Apple notarizes
# it and its ticket is stapled to it. APPLE_TEAM_ID, when set, must be the team of every piece of code.
#
# EB_MCP_REQUIRE_RELEASE=true (a tag) refuses anything less than a release: a Developer ID of APPLE_TEAM_ID on every
# piece of code, Apple's ticket on the app and on the disk image, and Sparkle with its feed in the app. With
# SPARKLE_PRIVATE_KEY (given on stdin to sign_update, never written to disk) the archive gets Sparkle's EdDSA signature
# next to it as <archive>.sparkle, checked right away; a release needs it.
#
#   scripts/package-app.sh <version>
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
cd "$here"
version="${1:?usage: $0 <version>}"
identity="${APPLE_SIGNING_IDENTITY:--}"
app="build/EB MCP.app"
dist="build/dist"

[ -d "$app" ] || { echo "No $app: build it with EB_MCP_RELEASE=1 scripts/build-app.sh" >&2; exit 1; }
plist="$app/Contents/Info.plist"
# The release takes the Tauri app's place: same identifier, so the same folder, keychain items and port.
[ "$(plutil -extract CFBundleIdentifier raw "$plist")" = "dev.sherin.ebmcp" ] || { echo "The app is not dev.sherin.ebmcp" >&2; exit 1; }
[ "$(plutil -extract CFBundleShortVersionString raw "$plist")" = "$version" ] || { echo "The app is not version $version" >&2; exit 1; }
[ "$(plutil -extract CFBundleExecutable raw "$plist")" = "EBMCP" ] || { echo "The bundle does not start EBMCP" >&2; exit 1; }
# Koppelen points Claude Desktop to the bridge next to the executable.
test -x "$app/Contents/MacOS/eb-mcp-bridge" || { echo "No eb-mcp-bridge in the bundle" >&2; exit 1; }
for code in "$app/Contents/MacOS/EBMCP" "$app/Contents/MacOS/eb-mcp-bridge"; do
    archs="$(lipo -archs "$code")"
    [[ "$archs" == *arm64* && "$archs" == *x86_64* ]] || { echo "$code is not for Apple silicon and Intel: $archs" >&2; exit 1; }
done
codesign --verify --deep --strict --verbose=2 "$app"
required="${EB_MCP_REQUIRE_RELEASE:-}"
if [ "$required" = "true" ]; then
    [ "$identity" != "-" ] || { echo "A release is never ad-hoc signed." >&2; exit 1; }
    [ -n "${APPLE_TEAM_ID:-}" ] || { echo "A release needs APPLE_TEAM_ID to check the team of its code." >&2; exit 1; }
    [ -n "${APPLE_API_KEY:-}" ] && [ -n "${APPLE_API_ISSUER:-}" ] && [ -n "${APPLE_API_KEY_PATH:-}" ] \
        || { echo "A release is notarized: the notarization key is missing." >&2; exit 1; }
    [ -n "${SPARKLE_PRIVATE_KEY:-}" ] || { echo "A release needs SPARKLE_PRIVATE_KEY to sign its update." >&2; exit 1; }
    xcrun stapler validate "$app"
    spctl --assess --type execute --verbose=2 "$app"
    plutil -extract SUFeedURL raw "$plist" > /dev/null 2>&1 || { echo "A release updates itself: the app has no SUFeedURL." >&2; exit 1; }
fi
# An app with a feed must carry the framework that reads it.
if plutil -extract SUFeedURL raw "$plist" > /dev/null 2>&1; then
    test -x "$app/Contents/Frameworks/Sparkle.framework/Versions/B/Autoupdate" || { echo "The app has a feed but no Sparkle.framework" >&2; exit 1; }
fi
if [ -n "${APPLE_TEAM_ID:-}" ]; then
    while IFS= read -r -d '' code; do
        details="$(codesign --display --verbose=2 "$code" 2>&1)"
        grep -q "^TeamIdentifier=${APPLE_TEAM_ID}$" <<< "$details" || { echo "Not signed by the team: $code" >&2; exit 1; }
    done < <(find "$app" \( -name '*.app' -o -name '*.xpc' -o -name '*.framework' -o -name Autoupdate -o -path '*/Contents/MacOS/*' \) -not -type l -print0)
fi

rm -rf "$dist"
mkdir -p "$dist"
export COPYFILE_DISABLE=1
archive="$dist/eb-mcp-native-macos.app.tar.gz"
tar -czf "$archive" -C build "EB MCP.app"
if [ -n "${SPARKLE_PRIVATE_KEY:-}" ]; then
    sign_update="$here/../.sparkle/bin/sign_update"
    [ -x "$sign_update" ] || { echo "No $sign_update: run node scripts/fetch-sparkle.mjs first." >&2; exit 1; }
    printf '%s' "$SPARKLE_PRIVATE_KEY" | "$sign_update" --ed-key-file - "$archive" > "$archive.sparkle"
    signature="$(sed -nE 's/.*sparkle:edSignature="([^"]+)".*/\1/p' "$archive.sparkle")"
    [ -n "$signature" ] || { echo "sign_update gave no signature." >&2; exit 1; }
    printf '%s' "$SPARKLE_PRIVATE_KEY" | "$sign_update" --verify --ed-key-file - "$archive" "$signature"
fi

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
ditto "$app" "$stage/EB MCP.app"
ln -s /Applications "$stage/Applications"
image="$dist/EB-MCP-native-$version.dmg"
hdiutil create -volname "EB MCP" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$image" > /dev/null

if [ "$identity" != "-" ]; then
    codesign --force --timestamp --sign "$identity" "$image"
    if [ -n "${APPLE_API_KEY:-}" ] && [ -n "${APPLE_API_ISSUER:-}" ] && [ -n "${APPLE_API_KEY_PATH:-}" ]; then
        result="$(mktemp)"
        xcrun notarytool submit "$image" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" \
            --wait --output-format json | tee "$result"
        status="$(plutil -extract status raw -o - "$result" 2>/dev/null || true)"
        rm -f "$result"
        [ "$status" = "Accepted" ] || { echo "Apple did not accept the disk image (status: ${status:-unknown})." >&2; exit 1; }
        xcrun stapler staple "$image"
        xcrun stapler validate "$image"
        spctl --assess --type open --context context:primary-signature --verbose=2 "$image"
    fi
fi
if [ "$required" = "true" ]; then
    xcrun stapler validate "$image" > /dev/null || { echo "A release's disk image carries Apple's ticket." >&2; exit 1; }
fi
ls -la "$dist"
