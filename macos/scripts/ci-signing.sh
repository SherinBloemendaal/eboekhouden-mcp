#!/usr/bin/env bash
# Decides how the release workflow signs the native app and, for a Developer ID, puts the certificate in a keychain of
# its own that lasts for the job, and the notarization key in RUNNER_TEMP. The same checks as the Tauri job's
# "Prepare signing" step (.github/workflows/release.yml), without Sparkle: build-app.sh signs it inside the app.
#
# Reads APPLE_CERTIFICATE, APPLE_CERTIFICATE_PASSWORD, APPLE_TEAM_ID, APPLE_API_KEY, APPLE_API_ISSUER and
# APPLE_API_KEY_P8, TAG ("true" for a release) and RUNNER_TEMP. Writes identity=<name or -> and notarize=<true|false>
# to GITHUB_OUTPUT. Outside a release, with none of the six secrets, the app gets an ad-hoc signature; a tag fails
# unless it finds all six, so a release is never ad-hoc signed or left without notarization.
set -euo pipefail

missing=()
for name in APPLE_CERTIFICATE APPLE_CERTIFICATE_PASSWORD APPLE_TEAM_ID APPLE_API_KEY APPLE_API_ISSUER APPLE_API_KEY_P8; do
    [ -n "${!name:-}" ] || missing+=("${name}")
done
if [ "${#missing[@]}" -gt 0 ]; then
    if [ "${TAG:-}" = "true" ]; then
        echo "A release is signed with a Developer ID and notarized, or not made. Missing: ${missing[*]}." >&2
        exit 1
    fi
    if [ "${#missing[@]}" -lt 6 ]; then
        echo "::warning::Ad-hoc signature: these secrets are missing: ${missing[*]}."
    else
        echo "No Developer ID here: an ad-hoc signature."
    fi
    echo "identity=-" >> "${GITHUB_OUTPUT}"
    echo "notarize=false" >> "${GITHUB_OUTPUT}"
    exit 0
fi

keychain="${RUNNER_TEMP}/native-signing.keychain-db"
keychain_password="$(openssl rand -hex 24)"
certificate="${RUNNER_TEMP}/native-certificate.p12"
security create-keychain -p "${keychain_password}" "${keychain}"
security set-keychain-settings -lut 21600 "${keychain}"
security unlock-keychain -p "${keychain_password}" "${keychain}"
printf '%s' "${APPLE_CERTIFICATE}" | base64 --decode > "${certificate}"
security import "${certificate}" -f pkcs12 -k "${keychain}" -P "${APPLE_CERTIFICATE_PASSWORD}" -T /usr/bin/codesign
rm -f "${certificate}"
# Apple's intermediate that issued the certificate: a runner without it finds no valid identity. Pinned, so nothing
# else can be put into the chain.
intermediate="${RUNNER_TEMP}/DeveloperIDG2CA.cer"
curl --fail --silent --show-error --location --retry 3 https://www.apple.com/certificateauthority/DeveloperIDG2CA.cer -o "${intermediate}"
echo "f16cd3c54c7f83cea4bf1a3e6a0819c8aaa8e4a1528fd144715f350643d2df3a  ${intermediate}" | shasum -a 256 --check --quiet
if ! imported="$(security import "${intermediate}" -k "${keychain}" 2>&1)"; then
    case "${imported}" in
        *"already exists"*) echo "The runner already has Apple's intermediate." ;;
        *) echo "${imported}" >&2; exit 1 ;;
    esac
fi
rm -f "${intermediate}"
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "${keychain_password}" "${keychain}" > /dev/null
# In front of the keychains that are already searched, so codesign finds the identity by its name.
existing=()
while IFS= read -r line; do
    line="${line#"${line%%[![:space:]]*}"}"
    line="${line#\"}"; line="${line%\"}"
    if [ -n "${line}" ]; then existing+=("${line}"); fi
done < <(security list-keychains -d user)
security list-keychains -d user -s "${keychain}" ${existing[@]+"${existing[@]}"}

# Only an identity whose chain to Apple checks out is listed as valid, so this also catches a certificate that expired
# or was revoked.
identity="$(security find-identity -v -p codesigning "${keychain}" | sed -nE 's/.*"(Developer ID Application: [^"]+)".*/\1/p' | head -n 1)"
if [ -z "${identity}" ]; then
    echo "APPLE_CERTIFICATE holds no valid Developer ID Application identity:" >&2
    security find-identity -p codesigning "${keychain}" >&2
    exit 1
fi
case "${identity}" in
    *"(${APPLE_TEAM_ID})") ;;
    *) echo "The certificate is not of team APPLE_TEAM_ID." >&2; exit 1 ;;
esac

# The key Apple notarizes with. Removed again when the job ends.
( umask 077; printf '%s\n' "${APPLE_API_KEY_P8}" > "${RUNNER_TEMP}/native-notarization-key.p8" )
xcrun notarytool history --key "${RUNNER_TEMP}/native-notarization-key.p8" --key-id "${APPLE_API_KEY}" --issuer "${APPLE_API_ISSUER}" > /dev/null \
    || { echo "Apple does not accept the notarization key (APPLE_API_KEY, APPLE_API_ISSUER, APPLE_API_KEY_P8)." >&2; exit 1; }

echo "identity=${identity}" >> "${GITHUB_OUTPUT}"
echo "notarize=true" >> "${GITHUB_OUTPUT}"
