#!/usr/bin/env bash
# Renders the icon files from src-tauri/icons/app.svg and app-small.svg: icon.icns of the Mac app, app-1024.png, and the 128x128.png the
# MCP server gives of itself; and the pictures of the menu bar item from tray.svg and tray-*.svg, into the Mac app, beside its
# app-icon.png. Needs rsvg-convert (brew install librsvg) and iconutil (macOS).
set -euo pipefail
cd "$(dirname "$0")/../src-tauri/icons"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

render() { rsvg-convert -w "$2" -h "$2" "$1" -o "$3"; }

render app.svg 1024 app-1024.png
render app.svg 128 128x128.png

# The small sizes get the simplified drawing instead of a blurry scaled-down one.
set="$tmp/icon.iconset"
mkdir "$set"
render app-small.svg 16 "$set/icon_16x16.png"
render app-small.svg 32 "$set/icon_16x16@2x.png"
render app-small.svg 32 "$set/icon_32x32.png"
render app.svg 64 "$set/icon_32x32@2x.png"
for px in 128 256 512; do
  render app.svg "$px" "$set/icon_${px}x${px}.png"
  render app.svg "$((px * 2))" "$set/icon_${px}x${px}@2x.png"
done
iconutil -c icns -o icon.icns "$set"

resources=../../macos/Sources/EBMCP/Resources
render app.svg 256 "$resources/app-icon.png"
# Template pictures of macOS, 18 points at @2x: the rest state and one for each state (Parts.swift).
for f in tray.svg tray-*.svg; do
  render "$f" 36 "$resources/${f%.svg}@2x.png"
done
