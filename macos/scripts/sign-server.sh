#!/usr/bin/env bash
# Signs eb-mcp-server, the server without windows, for macOS and has Apple notarize it.
#
#   macos/scripts/sign-server.sh <path to eb-mcp-server>
#
# Reads what ci-signing.sh decided:
#   APPLE_SIGNING_IDENTITY   a Developer ID Application identity in a keychain codesign searches, or "-" (also
#                            when unset) for an ad-hoc signature
#   NOTARIZE                 "true": Apple notarizes the program, with APPLE_API_KEY, APPLE_API_ISSUER and
#                            APPLE_API_KEY_PATH
#   APPLE_TEAM_ID            when set, the team the signature must be of
#   EB_MCP_REQUIRE_RELEASE   "true" (a tag): nothing less than a Developer ID and Apple's acceptance
#
# The identifier is fixed and the certificate is the app's, so macOS takes every release for the same program:
# what the Keychain lets this program read, it lets the next version read too.
#
# A program on its own has no place for Apple's ticket (only an app, a disk image or a package can carry one),
# so nothing is stapled: macOS asks Apple for the ticket the first time the program is started from a download
# that was marked as one. A download with curl or the install script carries no such mark.
set -euo pipefail

program="${1:?the path to eb-mcp-server}"
identifier="dev.sherin.ebmcp.server"
identity="${APPLE_SIGNING_IDENTITY:--}"
test -f "$program" || { echo "No program at $program." >&2; exit 1; }

if [ "$identity" = "-" ]; then
    if [ "${EB_MCP_REQUIRE_RELEASE:-}" = "true" ]; then
        echo "A release's server is signed with a Developer ID." >&2
        exit 1
    fi
    codesign --force --identifier "$identifier" --sign - "$program"
    codesign --verify --strict --verbose=2 "$program"
    echo "Ad-hoc signature: not notarized."
    exit 0
fi

# The hardened runtime, which Apple asks of everything it notarizes. No entitlements: the server needs none.
codesign --force --timestamp --options runtime --identifier "$identifier" --sign "$identity" "$program"
codesign --verify --strict --verbose=2 "$program"
details="$(codesign --display --verbose=2 "$program" 2>&1)"
printf '%s\n' "$details" | grep -qx "Identifier=${identifier}" || { echo "The signature names another identifier." >&2; exit 1; }
if [ -n "${APPLE_TEAM_ID:-}" ]; then
    printf '%s\n' "$details" | grep -qx "TeamIdentifier=${APPLE_TEAM_ID}" || { echo "The signature is not of team APPLE_TEAM_ID." >&2; exit 1; }
fi

if [ "${NOTARIZE:-}" != "true" ]; then
    if [ "${EB_MCP_REQUIRE_RELEASE:-}" = "true" ]; then
        echo "A release's server is notarized by Apple." >&2
        exit 1
    fi
    echo "Signed with a Developer ID, not notarized."
    exit 0
fi

# Apple takes an archive, not a bare program.
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
archive="$work/eb-mcp-server.zip"
ditto -c -k --keepParent "$program" "$archive"
xcrun notarytool submit "$archive" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" \
    --wait --timeout 30m --output-format json > "$work/notarization.json"
status="$(plutil -extract status raw -o - "$work/notarization.json" 2>/dev/null || true)"
if [ "$status" != "Accepted" ]; then
    echo "Apple did not accept the server (status: ${status:-unknown})." >&2
    submission="$(plutil -extract id raw -o - "$work/notarization.json" 2>/dev/null || true)"
    if [ -n "$submission" ]; then
        xcrun notarytool log "$submission" --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" >&2 || true
    fi
    exit 1
fi
echo "Apple notarized the server."
