#!/usr/bin/env bash
# Installs eb-mcp-server, EB MCP without windows, from the GitHub releases.
# https://github.com/SherinBloemendaal/eboekhouden-mcp
#
#   curl -fsSL https://raw.githubusercontent.com/SherinBloemendaal/eboekhouden-mcp/main/install.sh | bash
#
# It downloads the archive for this system (a Mac with Apple Silicon, or Linux x86_64), checks it against the
# release's SHA256SUMS, and puts the program in ~/.local/bin. Run it again to update.
#
#   EB_MCP_VERSION       the version to install, such as 0.9.1 (default: the latest release)
#   EB_MCP_INSTALL_DIR   the folder to put the program in (default: ~/.local/bin)
#
# It does not start or restart anything: `eb-mcp-server service on` does that.

if [ -z "${BASH_VERSION:-}" ]; then
  echo "error: install.sh requires bash" >&2
  exit 1
fi

set -euo pipefail

repo="SherinBloemendaal/eboekhouden-mcp"
version="${EB_MCP_VERSION:-}"
version="${version#v}"
dir="${EB_MCP_INSTALL_DIR:-${HOME}/.local/bin}"

fail() {
  echo "error: $*" >&2
  exit 1
}

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) target="aarch64-apple-darwin" ;;
  Linux-x86_64) target="x86_64-unknown-linux-gnu" ;;
  *) fail "there is no eb-mcp-server for $(uname -s) on $(uname -m): only macOS on Apple Silicon and Linux on x86_64" ;;
esac

command -v curl > /dev/null || fail "curl is needed to download the release"
if command -v sha256sum > /dev/null; then
  sum() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum > /dev/null; then
  sum() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
  fail "sha256sum or shasum is needed to check the download"
fi

if [ -n "${version}" ]; then
  base="https://github.com/${repo}/releases/download/v${version}"
else
  base="https://github.com/${repo}/releases/latest/download"
fi
archive="eb-mcp-server-${target}.tar.gz"

work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT

echo "Downloading ${archive} (${version:-latest release})"
# The file is looked at too: some versions of curl report success for a download that was refused.
download() {
  curl --fail --silent --show-error --location "${base}/$1" -o "${work}/$1" && [ -s "${work}/$1" ] \
    || fail "the download of ${base}/$1 failed: is there such a release?"
}
download "${archive}"
download SHA256SUMS

# The line of this archive, whether sha256sum wrote the name plain or with its binary mark.
expected="$(awk -v name="${archive}" '$2 == name || $2 == "*" name { print $1 }' "${work}/SHA256SUMS")"
[ -n "${expected}" ] || fail "SHA256SUMS of this release does not list ${archive}"
actual="$(sum "${work}/${archive}")"
[ "${expected}" = "${actual}" ] || fail "the checksum of ${archive} is ${actual}, and the release says ${expected}"
echo "Checksum matches SHA256SUMS"

tar -xzf "${work}/${archive}" -C "${work}" eb-mcp-server
chmod 755 "${work}/eb-mcp-server"
said="$("${work}/eb-mcp-server" --version)" || fail "the downloaded program does not start on this system"
case "${said}" in
  "eb-mcp-server "*) ;;
  *) fail "the downloaded program is not eb-mcp-server" ;;
esac
if [ -n "${version}" ] && [ "${said}" != "eb-mcp-server ${version}" ]; then
  fail "asked for ${version}, and the download is ${said}"
fi

mkdir -p "${dir}"
# Put next to the old one and moved over it, so a server that runs keeps its own copy until it is restarted
# and nothing ever starts half a file.
mv -f "${work}/eb-mcp-server" "${dir}/.eb-mcp-server.new"
mv -f "${dir}/.eb-mcp-server.new" "${dir}/eb-mcp-server"

echo "Installed ${said} in ${dir}/eb-mcp-server"
case ":${PATH}:" in
  *":${dir}:"*) ;;
  *) echo "${dir} is not in your PATH: call the program by its full path, or add the folder to your PATH." ;;
esac
echo "A service that runs still runs the old version: ${dir}/eb-mcp-server service on starts it again with this one."
