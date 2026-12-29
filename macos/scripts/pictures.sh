#!/usr/bin/env bash
# Pictures of the screens of the Mac app on the invented data of the demo, to lay beside their frames in Doop (docs/DESIGN.md).
#
#   macos/scripts/build-app.sh
#   macos/scripts/pictures.sh <folder> [name ...]    all of them, or only those whose name holds one of the words
#
# It needs a Mac somebody is logged in to, with a screen of at least 1200 by 800: the app shows its windows for a few seconds
# each, and what stands outside the screen is not in the picture.
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
app="$here/build/EB MCP Debug.app/Contents/MacOS/EBMCP"
out="${1:?usage: $0 <folder> [name ...]}"
shift
[ -x "$app" ] || { echo "Build the app first: macos/scripts/build-app.sh" >&2; exit 1; }
mkdir -p "$out"
helper="$(mktemp -d)"
trap 'rm -rf "$helper"' EXIT
clang -dynamiclib -fobjc-arc -framework AppKit -o "$helper/pictures.dylib" "$here/scripts/pictures.m"

wanted=("$@")
failed=0
found=0
picture() {
    local name="$1" look="$2" window="$3"
    shift 3
    if [ ${#wanted[@]} -gt 0 ]; then
        local word hit=
        for word in "${wanted[@]}"; do [[ "$name" == *"$word"* ]] && hit=1; done
        [ -n "$hit" ] || return 0
    fi
    found=1
    # The app can end well without a picture: a second copy hands over to one that already runs. So the file has to be there.
    rm -f "$out/$name.png"
    # A second try for a runner that is slow to show the first window.
    local after
    for after in "${first:-3}" 8; do
        if env ${window:+"EB_MCP_PICTURE_WINDOW=$window"} EB_MCP_PICTURE="$out/$name.png" EB_MCP_PICTURE_LOOK="$look" \
            EB_MCP_PICTURE_AFTER="$after" DYLD_INSERT_LIBRARIES="$helper/pictures.dylib" \
            "$app" --demo -ApplePersistenceIgnoreState YES "$@" >/dev/null 2>&1 && [ -s "$out/$name.png" ]; then
            echo "$name"
            return 0
        fi
    done
    echo "$name: no picture. Is another debug copy of EB MCP open?" >&2
    failed=1
}

for look in light dark; do
    for screen in dashboard accounts approvals requests connect; do
        picture "$screen-$look" "$look" "" --screen "$screen"
        for scene in empty quiet trouble long; do picture "$screen-$scene-$look" "$look" "" --screen "$screen" --scene "$scene"; done
    done
    picture "approvals-files-$look" "$look" "" --screen approvals --scene files
    picture "approvals-history-$look" "$look" "" --screen approvals --pane history
    # The answers wait until the sheet has been in sight for a while.
    first=6 picture "approvals-statement-$look" "$look" "" --screen approvals --pane statement
    # It changes after two seconds, and the answers wait after that.
    first=6 picture "approvals-changed-$look" "$look" "" --screen approvals --pane statement --changes
    first=6 picture "approvals-remark-$look" "$look" "" --screen approvals --pane statement-remark --changes
    # The smallest window there is, with its title bar.
    EB_MCP_PICTURE_SIZE="{860, 612}" first=8 picture "approvals-remark-low-$look" "$look" "" --screen approvals --pane remark --changes
    first=6 picture "approvals-changing-$look" "$look" "" --screen approvals --pane statement --changes often
    picture "requests-wait-$look" "$look" "" --screen requests --pane wait
    picture "requests-answer-$look" "$look" "" --screen requests --pane answer
    picture "accounts-updated-$look" "$look" "" --screen accounts --updated
    picture "requests-first-week-$look" "$look" "" --screen requests --first-week
    picture "connect-toasts-$look" "$look" "" --screen connect --pane toasts
    picture "panel-$look" "$look" "Menubalk" --show-panel
    picture "settings-$look" "$look" "Instellingen" --pane settings
done
[ "$found" = 1 ] || { echo "No picture has one of these words in its name: ${wanted[*]}" >&2; exit 1; }
exit "$failed"
