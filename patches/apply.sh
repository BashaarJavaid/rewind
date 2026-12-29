#!/bin/bash
# Applies patches/*.patch, in name order, to a clean Virtax v0.1.21 checkout under work/, all of them or none.
#   patches/apply.sh work/NAME
# The numbers have gaps on purpose: 0001-0010 the VMM and its tests, 0021-0022 the host module, 0040-0042 the worker,
# the control API, the SDK and vx.
# The series is staged, not committed: a change of your own on top of it is what `git diff` shows.
set -euo pipefail

commit=defc4b89c7bf02fb8206424f1e828d8444fabe9f # v0.1.21
here=$(cd "$(dirname "$0")" && pwd -P)
work=$(dirname "$here")/work

fail() { echo "apply: $*" >&2; exit 1; }

[ $# -eq 1 ] || fail "usage: patches/apply.sh work/NAME"
tree=$(cd "$1" 2>/dev/null && pwd -P) || fail "$1 is not a directory"
[[ $tree == "$work"/?* ]] || fail "$tree is not under $work"
[ "$(git -C "$tree" rev-parse --show-toplevel 2>/dev/null)" = "$tree" ] || fail "$tree is not the top of a Virtax checkout"
head=$(git -C "$tree" rev-parse HEAD)
[ "$head" = "$commit" ] || fail "$tree is at $head, not at v0.1.21 ($commit)"
dirty=$(git -C "$tree" status --porcelain)
[ -z "$dirty" ] || fail "$tree is not clean:"$'\n'"$dirty"

shopt -s nullglob
series=("$here"/*.patch)
if [ ${#series[@]} -gt 0 ]; then
    # One stream, not one argument each: git writes the tree after every file it is given.
    cat "${series[@]}" | git -C "$tree" apply --index --whitespace=nowarn - || fail "the series does not apply; nothing was changed"
fi
echo "apply: ${#series[@]} patches on v0.1.21 in $tree"
