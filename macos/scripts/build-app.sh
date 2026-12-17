#!/usr/bin/env bash
# Builds the debug app bundle "EB MCP Debug.app" into build/. It has a bundle identifier of its own
# (dev.sherin.ebmcp.native.debug) and runs its MCP server on port 47831, so it never meets the installed
# EB MCP. Ad-hoc signed.
#
#   scripts/build-app.sh                       builds the Rust core, the bindings and the app
#   open "build/EB MCP Debug.app" --args --demo     starts it with the invented demo data
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$here/.." && pwd)"
cd "$here"

scripts/build-rust.sh

swift build --product EBMCP
bin_path="$(swift build --product EBMCP --show-bin-path)"

app="build/EB MCP Debug.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin_path/EBMCP" "$app/Contents/MacOS/EBMCP"
for bundle in "$bin_path"/*.bundle; do
    [ -d "$bundle" ] || continue
    ditto "$bundle" "$app/Contents/Resources/$(basename "$bundle")"
done
cp Resources/Info.plist "$app/Contents/Info.plist"
cp "$repo/src-tauri/icons/icon.icns" "$app/Contents/Resources/AppIcon.icns"
# The app speaks Dutch: with an nl.lproj AppKit names its own menu items in Dutch too.
mkdir -p "$app/Contents/Resources/nl.lproj"

# Openen bij inloggen: a launch agent inside the bundle that SMAppService registers. It starts the app with
# --autostart, so the app opens in the menu bar only.
identifier="$(plutil -extract CFBundleIdentifier raw Resources/Info.plist)"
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

# One version for the whole app, the one in src-tauri/Cargo.toml.
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/src-tauri/Cargo.toml" | head -1)"
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Contents/Info.plist"

# Updates through Sparkle (Sources/EBMCP/Updater.swift), only in a build that is given a feed and the key its updates
# are signed with: then the framework from .sparkle (npm run sparkle) goes into the bundle and its settings into the
# Info.plist. Without them (any development build) the app has no updater at all.
if [ -n "${SPARKLE_FEED_URL:-}" ] || [ -n "${SPARKLE_PUBLIC_KEY:-}" ]; then
    [ -n "${SPARKLE_FEED_URL:-}" ] && [ -n "${SPARKLE_PUBLIC_KEY:-}" ] \
        || { echo "An updating build needs both SPARKLE_FEED_URL and SPARKLE_PUBLIC_KEY." >&2; exit 1; }
    [[ "$SPARKLE_PUBLIC_KEY" =~ ^[A-Za-z0-9+/]{43}=$ ]] || { echo "SPARKLE_PUBLIC_KEY is not an EdDSA public key." >&2; exit 1; }
    framework="$repo/.sparkle/Sparkle.framework"
    [ -d "$framework" ] || { echo "No $framework: run npm run sparkle first." >&2; exit 1; }
    mkdir -p "$app/Contents/Frameworks"
    ditto "$framework" "$app/Contents/Frameworks/Sparkle.framework"
    plist="$app/Contents/Info.plist"
    plutil -insert SUFeedURL -string "$SPARKLE_FEED_URL" "$plist"
    plutil -insert SUPublicEDKey -string "$SPARKLE_PUBLIC_KEY" "$plist"
    plutil -insert SUEnableAutomaticChecks -bool true "$plist"
    plutil -insert SUScheduledCheckInterval -integer 21600 "$plist"
    plutil -insert SUVerifyUpdateBeforeExtraction -bool true "$plist"
    echo "Sparkle is bundled; the app updates from $SPARKLE_FEED_URL"
fi

codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "Built $app ($version), ad-hoc signed"
