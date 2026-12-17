#!/usr/bin/env bash
# Builds the Rust core for the Swift package (src-tauri/ffi) and writes its bindings:
#   build/rust/libeb_mcp_ffi.a                   the static library the package links
#   Sources/CEbMcp/CEbMcp.h, module.modulemap    the C interface
#   Sources/EbMcpKit/EbMcpKit.swift              the Swift bindings
#
#   scripts/build-rust.sh            a debug build
#   scripts/build-rust.sh release    a release build
#
# CARGO_TARGET_DIR is honoured, as cargo does.
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$here/.." && pwd)"
manifest="$repo/src-tauri/Cargo.toml"
profile="${1:-debug}"
target_dir="${CARGO_TARGET_DIR:-$repo/src-tauri/target}"
# The app runs on macOS 26 and later; the C code inside the crates (ring, aws-lc) must agree.
export MACOSX_DEPLOYMENT_TARGET=26.0

case "$profile" in
  debug) cargo build --manifest-path "$manifest" --locked -p eb-mcp-ffi ;;
  release) cargo build --manifest-path "$manifest" --locked -p eb-mcp-ffi --release ;;
  *) echo "usage: $0 [debug|release]" >&2; exit 64 ;;
esac

library="$target_dir/$profile/libeb_mcp_ffi.a"
mkdir -p "$here/build/rust"
cp "$library" "$here/build/rust/libeb_mcp_ffi.a"

generated="$(mktemp -d)"
trap 'rm -rf "$generated"' EXIT
# The bindgen reads cargo metadata from the working directory, so it runs inside the workspace.
(cd "$repo/src-tauri" && cargo run --locked -q -p eb-mcp-ffi --features bindgen --bin uniffi-bindgen-swift -- \
  --swift-sources --headers --modulemap --module-name CEbMcp --modulemap-filename module.modulemap \
  "$library" "$generated")
cp "$generated/CEbMcp.h" "$generated/module.modulemap" "$here/Sources/CEbMcp/"
cp "$generated/EbMcpKit.swift" "$here/Sources/EbMcpKit/EbMcpKit.swift"
echo "Rust core ($profile) and its Swift bindings are in place."
