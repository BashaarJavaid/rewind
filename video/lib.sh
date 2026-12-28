# For the scenes here. They run on the host, from the top of a patched Virtax checkout that has this repository's folders
# in it, once video/prepare has run. Each runs in a tmux of its own, and the two lines on top say what is shown and on what
# host. What stands after a `$` is the command that runs, word for word; s2 alone shortens its three, and says so with `...`.
#   REHEARSE=FILE    nobody looks on: no key is waited for, and what the screen showed at each `frame` goes to FILE
set -euo pipefail
cd "$(dirname "$0")/.."
name=${0##*/}
state=target/video
programs=$PWD/target/video/programs
stock=/usr/local/lib/virtax-stock
tmux=(tmux -L rewind-video)
mkdir -p $state
export PATH=$HOME/.local/bin:$HOME/.cargo/bin:$PATH

# A processor that is itself in a machine says so.
kind="bare metal"
! grep -qw hypervisor /proc/cpuinfo || kind=nested
host="live, on a $kind host: $(sed -n 's/^model name[^:]*: *//p' /proc/cpuinfo | sort -u | head -1), $(nproc) processors, Linux $(uname -r)"
[ "$kind" != nested ] || host+="; nested: the host is itself a virtual machine"

on_stage() { # begins the tmux with this script in it, and shows it, unless this is within already
    [ -z "${ON_STAGE:-}" ] || return 0
    "${tmux[@]}" kill-server 2>/dev/null && sleep 0.5 || true
    : >"${REHEARSE:-/dev/null}"
    "${tmux[@]}" -f /dev/null new-session -d -s scene -x 140 -y 40 "sleep infinity"
    "${tmux[@]}" set -g status 2 \; set -g status-position top \; set -g status-style "bg=default,fg=default" \; \
        set -g @caption " " \; set -g @host "$host" \; set -g history-limit 5000 \; set -g mouse off \; \
        set -g status-format[0] "#[bold,fg=yellow]#{@caption}" \; set -g status-format[1] "#[dim]#{@host}" \; \
        set -g default-terminal tmux-256color \; set -g remain-on-exit off \; \
        set -g pane-border-format " #{pane_title} " \; set -g pane-border-style fg=colour244 \; \
        set -g pane-active-border-style fg=colour244 \; set -g allow-rename off
    "${tmux[@]}" respawn-pane -k -t scene -e ON_STAGE=1 -e "REHEARSE=${REHEARSE:-}" "$0 $* || { echo; echo '$name FAILED'; sleep 5; }"
    [ -z "${REHEARSE:-}" ] || { while "${tmux[@]}" has-session -t scene 2>/dev/null; do sleep 0.5; done; exit 0; }
    exec "${tmux[@]}" attach -t scene
}
caption() { "${tmux[@]}" set -g @caption "$*"; }
hold() { sleep "$1"; }
# Shows a command as typed, and runs it.
cmd() { printf '\033[1m$ %s\033[0m\n' "$1"; sleep 0.7; eval "$1"; }
say() { printf '%s\n' "$*"; }
frame() { # what all panes show now, for a rehearsal
    [ -n "${REHEARSE:-}" ] || return 0
    local pane
    {
        echo "---- $name, at ${1:-$((SECONDS - began)) s}"
        "${tmux[@]}" show -gv @caption
        "${tmux[@]}" show -gv @host
        for pane in $("${tmux[@]}" list-panes -t scene -F '#{pane_id}'); do
            "${tmux[@]}" display -p -t "$pane" '[#{pane_title}]'
            "${tmux[@]}" capture-pane -p -t "$pane" | sed 's/ *$//' | cat -s
        done
    } >>"$REHEARSE"
}
# All is ready: the recording is started now, and the key begins the scene.
ready() {
    # The window and not this pane, which some scenes have split by now.
    local wide high
    read -r wide high < <("${tmux[@]}" display -p -t "$TMUX_PANE" '#{window_width} #{window_height}')
    caption "$name is ready: start the recording, then press a key$([ "$wide" -ge 138 ] && [ "$high" -ge 38 ] ||
        echo ". THE TERMINAL IS TOO SMALL: it wants 138 columns and 40 lines")"
    [ -n "${REHEARSE:-}" ] || read -rsn1
    clear
    began=$SECONDS
}
over() {
    local took=$((SECONDS - began))
    frame "its end"
    [ -z "${REHEARSE:-}" ] || echo "==== $name took $took s" >>"$REHEARSE"
    hold 1
    caption "$name is over ($took s): stop the recording, then press a key"
    [ -n "${REHEARSE:-}" ] || read -rsn1
}

# Which programs run on the host: the release's own, or those of patches/.
in_place() { # stock | patched
    local from=$stock program
    [ "$1" = stock ] || from=$programs
    for program in vmm worker control; do
        cmp -s "/usr/local/bin/virtax-$program" "$from/virtax-$program" || return 1
    done
}
needs() { in_place "$1" || { echo "$name: the $1 programs are not in place: run video/prepare $1"; sleep 5; exit 1; }; }

# A number of MEASUREMENTS.md, so that what stands on the screen is what stands there: measured BLOCK ROW COLUMN, from the
# bare-metal block if it was run. ROW is what the table's line begins with.
measured_on() { awk -v b="<!-- bare $1 -->" '$0 == b { on = 1; next } on { exit !/Not run/ }' MEASUREMENTS.md && echo nested || echo bare; }
measured() {
    local value
    value=$(awk -v b="<!-- $(measured_on "$1") $1 -->" -v row="$2" -v c="$3" -F' *[|] *' '
        $0 == b { on = 1; next } on && /<!-- end -->/ { exit } on && index($0, row) == 1 { print $(c + 1); exit }' MEASUREMENTS.md)
    [ -n "$value" ] || { echo "no such number: $*" >&2; exit 1; }
    printf %s "$value"
}
