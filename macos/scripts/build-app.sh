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

# One version for the whole app, the one in src-tauri/Cargo.toml.
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/src-tauri/Cargo.toml" | head -1)"
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Contents/Info.plist"

codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "Built $app ($version), ad-hoc signed"
