#!/usr/bin/env bash
# Hands the archives of a release over from one job to the next, in the draft of that release. So a
# release needs nothing of the storage of GitHub Actions, which all repositories of the owner share
# and which can be used up. What is attached to a release does not count there.
#
#   release.sh draft               makes the draft and prints its number. One of an earlier run goes first
#   release.sh put DRAFT FILE      puts a file in it, in the place of one with that name, and prints its checksum
#   release.sh check DRAFT FOLDER  gets every file out of it into the folder, and writes SHA256SUMS there and in
#                                  the draft. On stdin a line for each file, as sha256sum writes it, with the
#                                  checksum the job that made it gave
#   release.sh publish DRAFT       brings it out
#
# Only who may write to the repository sees a draft. A release that is out is never touched: every
# command stops for one.
#
# It reads GH_TOKEN (contents: write), TAG, and the GITHUB_API_URL and GITHUB_REPOSITORY of the runner;
# `draft` also PRERELEASE (true or false), NOTES, a file with the text, and TITLE. Without NOTES GitHub
# writes the text, and without TITLE it is called as the tag. `check` also MADE_AFTER: the names of what the
# last job puts in after it, with a space between, so that this job can run again.
#
# With curl and jq, for neither the runners on Linux nor the one on the Mac has gh. For the bash 3.2 of a Mac.
set -euo pipefail

repo="${GITHUB_API_URL:?}/repos/${GITHUB_REPOSITORY:?}"
: "${GH_TOKEN:?}" "${TAG:?}"

fail() {
  echo "error: $*" >&2
  exit 1
}

# The token goes in over a file descriptor: a command line can be read by others on the machine.
request() {
  curl --silent --show-error --fail-with-body --connect-timeout 20 --max-time 600 \
    --header @<(printf 'Authorization: Bearer %s\n' "${GH_TOKEN}") \
    --header 'X-GitHub-Api-Version: 2022-11-28' "$@"
}

# call METHOD URL [more for curl]: prints what GitHub answers.
call() {
  local method="$1" url="$2" answer
  shift 2
  answer="$(request --request "${method}" --header 'Accept: application/vnd.github+json' "$@" "${url}")" || {
    echo "${method} ${url}: ${answer}" >&2
    return 1
  }
  printf '%s\n' "${answer}"
}

# Three times, for what can be done twice. Not with --retry of curl: that puts the answers behind each other.
again() {
  local try
  for try in 1 2 3; do
    "$@" && return
    [ "${try}" -eq 3 ] || sleep "${PAUSE:-10}"
  done
  return 1
}
get() { again call GET "$1"; }
delete() { again call DELETE "$1" > /dev/null; }

checksum() {
  if command -v sha256sum > /dev/null 2>&1; then sha256sum < "$1"; else shasum -a 256 < "$1"; fi | cut -d ' ' -f 1
}

# The draft with this number. Stops when it is out, or is of another tag.
the_draft() {
  local release
  [[ "$1" =~ ^[0-9]+$ ]] || fail "there is no number of a draft: \"$1\""
  release="$(get "${repo}/releases/$1")" || fail "the draft $1 of ${TAG} cannot be read"
  jq -e --arg tag "${TAG}" '.tag_name == $tag' <<< "${release}" > /dev/null || fail "release $1 is not of ${TAG}"
  jq -e '.draft == true' <<< "${release}" > /dev/null || fail "${TAG} is out already, and nothing of it is changed"
  printf '%s\n' "${release}"
}

# What is in the draft, for each file a line: number, state, name.
files() {
  local answer
  answer="$(get "${repo}/releases/$1/assets?per_page=100")" || fail "the files of the draft cannot be read"
  jq -r '.[] | "\(.id) \(.state) \(.name)"' <<< "${answer}"
}

# Takes the file with this name out of the draft, also one that came in by half.
take_out() {
  local all number state name
  all="$(files "$1")" || exit 1
  while read -r number state name; do
    if [ "${name}" = "$2" ]; then
      echo "taking out ${name} (${state}) of an earlier try" >&2
      delete "${repo}/releases/assets/${number}" || fail "${name} cannot be taken out of the draft"
    fi
  done <<< "${all}"
}

draft() {
  local page=1 answer found='' release number out author notes=()
  while :; do
    answer="$(get "${repo}/releases?per_page=100&page=${page}")" || fail "the releases cannot be read"
    found+="$(jq -r --arg tag "${TAG}" '.[] | select(.tag_name == $tag) | "\(.id) \(.draft) \(.author.login)"' <<< "${answer}")"$'\n'
    [ "$(jq length <<< "${answer}")" -eq 100 ] || break
    page=$((page + 1))
  done

  # First look at all of them, and only then take one away.
  while read -r number out author; do
    [ -n "${number}" ] || continue
    [ "${out}" = true ] || fail "${TAG} is out already, and nothing of it is changed"
    [ "${author}" = 'github-actions[bot]' ] || fail "there is a draft of ${TAG} that ${author} made: look at it, and take it away by hand"
  done <<< "${found}"
  while read -r number out author; do
    [ -n "${number}" ] || continue
    echo "taking away the draft ${number} of an earlier run" >&2
    the_draft "${number}" > /dev/null
    delete "${repo}/releases/${number}" || fail "the draft ${number} cannot be taken away"
  done <<< "${found}"

  if [ -n "${NOTES:-}" ]; then
    notes=(--rawfile text "${NOTES}")
  else
    notes=(--argjson text null)
  fi
  release="$(jq -n --arg tag "${TAG}" --arg title "${TITLE:-${TAG}}" --argjson prerelease "${PRERELEASE:?}" "${notes[@]}" \
    '{tag_name: $tag, name: $title, draft: true, prerelease: $prerelease}
      + if $text == null then {generate_release_notes: true} else {body: $text} end' |
    call POST "${repo}/releases" --data-binary @-)" || fail "the draft of ${TAG} cannot be made"
  jq -er 'select(.draft == true) | .id' <<< "${release}" || fail "GitHub made no draft of ${TAG}"
}

put() {
  local file="$2" name sum release upload kind answer try
  name="${file##*/}"
  [ -s "${file}" ] || fail "there is nothing in ${file}"
  sum="$(checksum "${file}")"
  release="$(the_draft "$1")" || exit 1
  upload="$(jq -r '.upload_url | sub("\\{.*"; "")' <<< "${release}")"
  case "${name}" in
    *.tar.gz) kind=application/gzip ;;
    *) kind=application/octet-stream ;;
  esac
  for try in 1 2 3; do
    # What broke off can have left a part of the file, and then GitHub refuses the name.
    take_out "$1" "${name}"
    if answer="$(call POST "${upload}?name=${name}" --header "Content-Type: ${kind}" --upload-file "${file}")"; then
      jq -e --arg name "${name}" --arg digest "sha256:${sum}" \
        '.name == $name and .state == "uploaded" and .digest == $digest' <<< "${answer}" > /dev/null ||
        fail "${name} is not in the draft as it is here"
      echo "${name} is in the draft of ${TAG}: ${sum}" >&2
      printf '%s\n' "${sum}"
      return
    fi
    echo "${name} did not get there, try ${try} of 3" >&2
    sleep "${PAUSE:-10}"
  done
  fail "${name} cannot be put in the draft"
}

check() {
  local folder="$2" said line names all found number state name
  said="$(LC_ALL=C sort -k 2)"
  while IFS= read -r line; do
    [[ "${line}" =~ ^[0-9a-f]{64}\ \ [A-Za-z0-9._-]+$ ]] || fail "no checksum came with this file: \"${line}\""
  done <<< "${said}"
  names="$(cut -c 67- <<< "${said}")"
  [ -z "$(uniq -d <<< "${names}")" ] || fail "a file is named twice"
  the_draft "$1" > /dev/null

  # Of an earlier try of this job. They are written anew.
  for name in SHA256SUMS ${MADE_AFTER:-}; do take_out "$1" "${name}"; done
  all="$(files "$1")" || exit 1
  found="$(cut -d ' ' -f 3- <<< "${all}" | LC_ALL=C sort)"
  if [ "${found}" != "$(LC_ALL=C sort <<< "${names}")" ]; then
    diff <(LC_ALL=C sort <<< "${names}") <(printf '%s\n' "${found}") >&2 || true
    fail "other files are in the draft than belong there (< is missing, > is too many)"
  fi

  mkdir -p "${folder}"
  [ -z "$(ls -A "${folder}")" ] || fail "${folder} is not empty"
  while read -r number state name; do
    [ "${state}" = uploaded ] || fail "${name} is not whole in the draft (${state})"
    # GitHub sends it on to its storage, and curl does not take the token along to another server.
    again request --location --header 'Accept: application/octet-stream' \
      --output "${folder}/${name}" "${repo}/releases/assets/${number}" || fail "${name} cannot be read from the draft"
  done <<< "${all}"

  while IFS= read -r name; do
    printf '%s  %s\n' "$(checksum "${folder}/${name}")" "${name}"
  done <<< "${names}" > "${folder}/SHA256SUMS"
  diff <(printf '%s\n' "${said}") "${folder}/SHA256SUMS" >&2 ||
    fail "what is in the draft is not what was built (< is what the job that built it said)"
  put "$1" "${folder}/SHA256SUMS" > /dev/null
  cat "${folder}/SHA256SUMS"
}

publish() {
  local here there answer
  the_draft "$1" > /dev/null
  # GitHub would make a tag that is gone anew, on the newest commit.
  here="$(git rev-parse HEAD)"
  answer="$(get "${repo}/commits/refs/tags/${TAG}")" || fail "the tag ${TAG} is not there"
  there="$(jq -r .sha <<< "${answer}")"
  [ "${there}" = "${here}" ] || fail "${TAG} is now ${there}, and this was built from ${here}"
  answer="$(files "$1")" || exit 1
  grep -q ' uploaded SHA256SUMS$' <<< "${answer}" || fail "there is no SHA256SUMS in the draft: it was not checked"
  answer="$(again call PATCH "${repo}/releases/$1" --data-binary '{"draft": false}')" || fail "${TAG} cannot be brought out"
  jq -er 'select(.draft == false) | .html_url' <<< "${answer}" || fail "${TAG} is still a draft"
}

case "${1:-} $#" in
  'draft 1' | 'put 3' | 'check 3' | 'publish 2') "$@" ;;
  *) fail "usage: release.sh draft | put DRAFT FILE | check DRAFT FOLDER | publish DRAFT" ;;
esac
