#!/bin/bash
# What a mark's freeze does in the kernel: every write-protected stretch, with what it calls and how long each took (ftrace's
# function graph). From the top of the patched checkout, the host module loaded, one minute. Needs tracefs: a stock Ubuntu
# kernel has it, boxd's does not, so this was not run yet. Its times include the tracer's own; use steps.sh for the total.
#   freeze-trace.sh [PAGES] >freeze.trace
set -euo pipefail
export VMM=${VMM:-$PWD/target/release/virtax-vmm}
trace=/sys/kernel/tracing
put() { sudo sh -c "echo '$2' >$trace/$1"; }
sudo test -d $trace/events || sudo mount -t tracefs none $trace
end() { put tracing_on 0; put current_tracer nop; put set_graph_function ''; put max_graph_depth 0; }
trap end EXIT
put buffer_size_kb 4096
put set_graph_function virtax_protect
put max_graph_depth 6
put current_tracer function_graph
put tracing_on 1
rewind/run cycle --pages "${1:-1000}" --rewinds 2 2>&1 | grep -aE '^mark' >&2
put tracing_on 0
sudo cat $trace/trace
