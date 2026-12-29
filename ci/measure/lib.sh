# For the scripts here, which run on the host, from the top of a patched Virtax checkout that has this repository's
# folders in it, under the host's lock (ci/on-host.sh --exclusive) and with no campaign running.
# Each prints the host, the date and its command first, then all that the tools say. A line that begins with `@` is one
# run's result, for ci/measure/report. RUNS (5) is how many clean runs each row needs.
set -euo pipefail
cd "$(dirname "$0")/../.."
RUNS=${RUNS:-5}
files=${FILES:-$HOME/virtax-try}
kernel=${KERNEL:-/usr/share/virtax/guest/bzImage}
vmm=${VMM:-$PWD/target/release/virtax-vmm}
said=$(mktemp)
trap 'rm -f "$said"' EXIT

# The loaded host module, by its build ID: its srcversion is the same for the release's and for one with patches/0021, as that
# covers the C sources alone.
module() {
    [ -d /sys/module/virtax_host ] || { echo "not loaded"; return; }
    sudo tail -c 20 /sys/module/virtax_host/notes/.note.gnu.build-id | od -An -tx1 | tr -d ' \n'
}

facts() {
    local set= name
    for name in SECONDS_EACH LONG LONGEST WAYS WHOLE FIRST SERIES WHOLE_HOST MACHINES REWINDS KERNEL COPY_BACK LEG; do [ -z "${!name:-}" ] || set+="$name=${!name} "; done
    echo "command: RUNS=$RUNS ${set}ci/measure/${0##*/}$([ $# = 0 ] || printf ' %q' "$@")"
    echo "date: $(date -u +%FT%TZ)"
    # A processor that is itself in a machine says so.
    local kind=bare
    ! grep -qw hypervisor /proc/cpuinfo || kind=nested
    echo "@ host kind=$kind cpus=$(nproc) memory=$(awk '/MemTotal/ { printf "%.0f", $2 / 1048576 }' /proc/meminfo)GiB kernel=$(uname -r) date=$(date -u +%F)"
    echo "@ cpu $(sed -n 's/^model name[^:]*: *//p' /proc/cpuinfo | sort -u | head -1)"
    echo "@ board $(cat /sys/class/dmi/id/sys_vendor /sys/class/dmi/id/product_name 2>/dev/null | tr '\n' ' ')"
    echo "host module: $(module)"
    [ ! -x "$vmm" ] || echo "vmm: $(sha256sum "$vmm")"
}

ticks() { awk '/^cpu / { for (i = 2; i <= 9; i++) all += $i; print all, $5 + $6, $9 }' /proc/stat; }

builds() { pgrep -ax 'cargo|rustc|cc1|clang.*|zig|ld|make' || true; }

# The host is quiet before a run: over 3 s, all else on it takes less than half of one processor.
begin() {
    local try a i s a2 i2 s2
    for try in $(seq 40); do
        read -r a i s < <(ticks); sleep 3; read -r a2 i2 s2 < <(ticks)
        busy=$(awk -v a=$((a2 - a)) -v i=$((i2 - i)) -v n="$(nproc)" 'BEGIN { printf "%.0f", 100 * n * (a - i) / a }')
        [ "$busy" -ge 50 ] || break
        sleep 5
    done
    uptime
    echo "busy before: $busy% of one processor"
    clean=yes
    [ "$busy" -lt 50 ] && [ -z "$(builds)" ] || clean=no
    others=$(pgrep -cx 'virtax-vmm|vmm\..*|.*\.vmm' || true)
    read -r all_then _ steal_then < <(ticks)
}

# After it: no build beside it, no machine of anyone else, and the host of this host kept no more than 2% for itself.
finish() {
    local all steal
    read -r all _ steal < <(ticks)
    steal=$(awk -v s=$((steal - steal_then)) -v a=$((all - all_then)) 'BEGIN { printf "%.1f", 100 * s / a }')
    uptime
    [ -z "$(builds)" ] && [ "$(pgrep -cx 'virtax-vmm|vmm\..*|.*\.vmm' || true)" -le "$others" ] &&
        awk -v s="$steal" 'BEGIN { exit s > 2 }' || clean=no
    echo "stolen: $steal%; clean: $clean"
}

# How many clean runs a row has. `wanted ROW`: whether it needs one more. `count ROW` after `finish`.
declare -A has
wanted() { [ "${has[$1]:-0}" -lt "$RUNS" ]; }
count() { [ "$clean" = no ] || has[$1]=$((${has[$1]:-0} + 1)); }
rounds() { seq $((RUNS * 2)); }
# Says which rows have fewer clean runs than were asked for, and fails then.
enough() {
    local row short=0
    for row in "$@"; do wanted "$row" && { echo "NOT ENOUGH clean runs: $row: ${has[$row]:-0} of $RUNS"; short=1; }; done
    return $short
}

# The medians and p99s of the table that `rewind/run` prints, as words.
times() { awk '/median +p99/ { on = 1; next } on && NF == 4 { gsub(/[()]/, "", $1); printf "%s=%s %s_p99=%s ", $1, $2, $1, $3; if ($1 == "pages") on = 0 }' "$said"; }
