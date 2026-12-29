#!/bin/bash
# Copies a Virtax checkout, work/NAME, to a host, into its own folder there, and runs a command in it.
#   ci/on-host.sh [--exclusive] NAME COMMAND...
# COMMAND is one shell line for a login shell. Build output (target/) stays on the host between runs.
# --exclusive holds the host-wide lock while the command runs: always use it to swap the VMM binary, reload the
# module or restart Virtax. A second one waits up to REWIND_LOCK_WAIT seconds (3600), then fails.
# The host is REWIND_HOST, as ssh takes it. A command keeps running, lock and all, if this script is interrupted.
set -euo pipefail

host=${REWIND_HOST:?set it to the host, as USER@ADDRESS}
wait=${REWIND_LOCK_WAIT:-3600}
usage() { echo "usage: ci/on-host.sh [--exclusive] NAME COMMAND..." >&2; exit 2; }

# In single quotes for any POSIX shell: ssh hands its words to the host's own shell.
quoted() { printf "'%s'" "$(printf %s "$1" | sed "s/'/'\\\\''/g")"; }

exclusive=
if [ "${1:-}" = --exclusive ]; then exclusive=1; shift; fi
[ $# -ge 2 ] && [[ $1 =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || usage
name=$1; shift
tree=$(cd "$(dirname "$0")/.." && pwd)/work/$name
[ -d "$tree" ] || { echo "on-host: $tree does not exist" >&2; exit 1; }

ssh "$host" "mkdir -p work/$name"
rsync -az --delete --exclude /target --exclude /.git "$tree/" "$host:work/$name/"

run="cd ~/work/$name && $*"
if [ -z "$exclusive" ]; then
    exec ssh "$host" "bash -lc $(quoted "$run")"
fi
exec ssh "$host" "bash -s -- $name $wait $(quoted "$run")" <<'REMOTE'
lock=/run/lock/rewind-host.lock
exec 9<>"$lock"
if ! flock -n 9; then
    echo "on-host: the host is held by $(cat "$lock"); waiting up to $2 s" >&2
    flock -w "$2" 9 || { echo "on-host: gave up after $2 s: the host is still held by $(cat "$lock")" >&2; exit 75; }
fi
echo "$1 since $(date -u +%FT%TZ)" >"$lock"
bash -lc "$3" 9>&- </dev/null
REMOTE
