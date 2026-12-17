#!/usr/bin/env bash
# Builds the native app bundle into build/.
#
#   scripts/build-app.sh                            "EB MCP Debug.app": its own bundle identifier
#                                                   (dev.sherin.ebmcp.native.debug) and port 47831, so it never meets
#                                                   the installed EB MCP. Ad-hoc signed.
#   open "build/EB MCP Debug.app" --args --demo     starts it with the invented demo data
#
#   EB_MCP_RELEASE=1 scripts/build-app.sh           "EB MCP.app": the release, with the Tauri app's bundle identifier
#                                                   (dev.sherin.ebmcp), so it reads the same folder, keychain items and
#                                                   port. For Apple silicon and Intel. Built by the release workflow;
#                                                   never start it next to an installed EB MCP.
#
# Settings, all optional, from the environment:
#   EB_MCP_VERSION, EB_MCP_BUILD          the version users see and the build number Sparkle compares
#                                         (default: the version in src-tauri/Cargo.toml, for both)
#   SPARKLE_FEED_URL, SPARKLE_PUBLIC_KEY  the update feed and the EdDSA key its updates are signed with; without them
#                                         the app has no updater
#   APPLE_SIGNING_IDENTITY                a Developer ID Application identity in a keychain codesign searches; signs
#                                         every piece of code with the hardened runtime. Default "-": ad-hoc
#   APPLE_API_KEY, APPLE_API_ISSUER, APPLE_API_KEY_PATH
#                                         the App Store Connect API key that notarizes; with a Developer ID, Apple
#                                         notarizes the app and its ticket is stapled to it
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$here/.." && pwd)"
cd "$here"

release="${EB_MCP_RELEASE:-}"
identity="${APPLE_SIGNING_IDENTITY:--}"
target_dir="${CARGO_TARGET_DIR:-$repo/src-tauri/target}"
export MACOSX_DEPLOYMENT_TARGET=26.0

if [ -n "$release" ]; then
    name="EB MCP"
    identifier="dev.sherin.ebmcp"
    scripts/build-rust.sh universal
    swift_flags=(-c release --arch arm64 --arch x86_64)
else
    name="EB MCP Debug"
    identifier="$(plutil -extract CFBundleIdentifier raw Resources/Info.plist)"
    scripts/build-rust.sh
    swift_flags=()
fi

swift build ${swift_flags[@]+"${swift_flags[@]}"} --product EBMCP
bin_path="$(swift build ${swift_flags[@]+"${swift_flags[@]}"} --product EBMCP --show-bin-path)"

app="build/$name.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin_path/EBMCP" "$app/Contents/MacOS/EBMCP"
for bundle in "$bin_path"/*.bundle; do
    [ -d "$bundle" ] || continue
    ditto "$bundle" "$app/Contents/Resources/$(basename "$bundle")"
done
cp Resources/Info.plist "$app/Contents/Info.plist"
plist="$app/Contents/Info.plist"
plutil -replace CFBundleName -string "$name" "$plist"
plutil -replace CFBundleDisplayName -string "$name" "$plist"
plutil -replace CFBundleIdentifier -string "$identifier" "$plist"
cp "$repo/src-tauri/icons/icon.icns" "$app/Contents/Resources/AppIcon.icns"
# The app speaks Dutch: with an nl.lproj AppKit names its own menu items in Dutch too.
mkdir -p "$app/Contents/Resources/nl.lproj"

# eb-mcp-bridge, next to the app's executable: Koppelen points Claude Desktop there (the core's bridge_path), at the
# same place in the bundle as the Tauri app had it.
bridge_manifest="$repo/src-tauri/bridge/Cargo.toml"
if [ -n "$release" ]; then
    for triple in aarch64-apple-darwin x86_64-apple-darwin; do
        cargo build --manifest-path "$bridge_manifest" --locked --release --target "$triple"
    done
    lipo -create -output "$app/Contents/MacOS/eb-mcp-bridge" \
        "$target_dir/aarch64-apple-darwin/release/eb-mcp-bridge" "$target_dir/x86_64-apple-darwin/release/eb-mcp-bridge"
else
    cargo build --manifest-path "$bridge_manifest" --locked
    cp "$target_dir/debug/eb-mcp-bridge" "$app/Contents/MacOS/eb-mcp-bridge"
fi

# Openen bij inloggen: a launch agent inside the bundle that SMAppService registers. It starts the app with
# --autostart, so the app opens in the menu bar only.
mkdir -p "$app/Contents/Library/LaunchAgents"
agent="$app/Contents/Library/LaunchAgents/$identifier.autostart.plist"
plutil -create xml1 "$agent"
plutil -insert Label -string "$identifier.autostart" "$agent"
plutil -insert BundleProgram -string "Contents/MacOS/EBMCP" "$agent"
plutil -insert ProgramArguments -array "$agent"
plutil -insert ProgramArguments.0 -string "Contents/MacOS/EBMCP" "$agent"
plutil -insert ProgramArguments.1 -string "--autostart" "$agent"
plutil -insert RunAtLoad -bool true "$agent"
plutil -insert LimitLoadToSessionType -string "Aqua" "$agent"

# One version for the whole app, the one in src-tauri/Cargo.toml, unless the release gives its own.
version="${EB_MCP_VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/src-tauri/Cargo.toml" | head -1)}"
build="${EB_MCP_BUILD:-$version}"
plutil -replace CFBundleShortVersionString -string "$version" "$plist"
plutil -replace CFBundleVersion -string "$build" "$plist"

# Updates through Sparkle (Sources/EBMCP/Updater.swift), only in a build that is given a feed and the key its updates
# are signed with: then the framework from .sparkle (npm run sparkle) goes into the bundle and its settings into the
# Info.plist. Without them (any development build) the app has no updater at all.
sparkle=""
if [ -n "${SPARKLE_FEED_URL:-}" ] || [ -n "${SPARKLE_PUBLIC_KEY:-}" ]; then
    [ -n "${SPARKLE_FEED_URL:-}" ] && [ -n "${SPARKLE_PUBLIC_KEY:-}" ] \
        || { echo "An updating build needs both SPARKLE_FEED_URL and SPARKLE_PUBLIC_KEY." >&2; exit 1; }
    [[ "$SPARKLE_PUBLIC_KEY" =~ ^[A-Za-z0-9+/]{43}=$ ]] || { echo "SPARKLE_PUBLIC_KEY is not an EdDSA public key." >&2; exit 1; }
    framework="$repo/.sparkle/Sparkle.framework"
    [ -d "$framework" ] || { echo "No $framework: run npm run sparkle first." >&2; exit 1; }
    mkdir -p "$app/Contents/Frameworks"
    sparkle="$app/Contents/Frameworks/Sparkle.framework"
    ditto "$framework" "$sparkle"
    plutil -insert SUFeedURL -string "$SPARKLE_FEED_URL" "$plist"
    plutil -insert SUPublicEDKey -string "$SPARKLE_PUBLIC_KEY" "$plist"
    plutil -insert SUEnableAutomaticChecks -bool true "$plist"
    plutil -insert SUScheduledCheckInterval -integer 21600 "$plist"
    plutil -insert SUVerifyUpdateBeforeExtraction -bool true "$plist"
    echo "Sparkle is bundled; the app updates from $SPARKLE_FEED_URL"
fi

if [ "$identity" = "-" ]; then
    # lipo leaves the universal bridge unsigned, and a bundle signs only what is signed inside it.
    codesign --force --sign - "$app/Contents/MacOS/eb-mcp-bridge"
    codesign --force --sign - "$app"
    codesign --verify --strict "$app"
    echo "Built $app ($version, build $build), ad-hoc signed"
    exit 0
fi

# A Developer ID: every piece of code is signed by the team with the hardened runtime and a secure timestamp, inside
# out, as Apple's notarization asks. Sparkle ships ad-hoc signed, so its helpers are signed here too, the way the
# release workflow signs them for the Tauri app. The app gets the Tauri app's entitlements.
sign() { codesign --force --timestamp --options runtime --sign "$identity" "$@"; }
if [ -n "$sparkle" ]; then
    versioned="$sparkle/Versions/B"
    [ -d "$versioned" ] || { echo "Sparkle.framework has no Versions/B: check the signing paths." >&2; exit 1; }
    sign "$versioned/XPCServices/Installer.xpc"
    # The downloader keeps the entitlements Sparkle gave it.
    sign --preserve-metadata=entitlements "$versioned/XPCServices/Downloader.xpc"
    sign "$versioned/Autoupdate"
    sign "$versioned/Updater.app"
    sign "$sparkle"
fi
sign "$app/Contents/MacOS/eb-mcp-bridge"
sign --entitlements "$repo/src-tauri/Entitlements.plist" "$app"
codesign --verify --deep --strict --verbose=2 "$app"

if [ -z "${APPLE_API_KEY:-}" ] || [ -z "${APPLE_API_ISSUER:-}" ] || [ -z "${APPLE_API_KEY_PATH:-}" ]; then
    echo "Built $app ($version, build $build), signed by $identity, not notarized"
    exit 0
fi

# Apple notarizes the app; its ticket is stapled to it, so Gatekeeper accepts it also offline.
archive="$(mktemp -d)/EB MCP.zip"
ditto -c -k --keepParent "$app" "$archive"
result="$(mktemp)"
xcrun notarytool submit "$archive" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" \
    --wait --output-format json | tee "$result"
status="$(plutil -extract status raw -o - "$result" 2>/dev/null || true)"
rm -rf "$(dirname "$archive")" "$result"
[ "$status" = "Accepted" ] || { echo "Apple did not accept the app (status: ${status:-unknown})." >&2; exit 1; }
xcrun stapler staple "$app"
xcrun stapler validate "$app"
spctl --assess --type execute --verbose=2 "$app"
echo "Built $app ($version, build $build), signed by $identity and notarized"
