#!/bin/bash
# The steps of a mark, us, on a VMM with steps.patch: from the top of the patched checkout. About 2 minutes.
#   steps.sh [ROUNDS] [PAGES...]     PIN=1: on one processor of the host
export VMM=$PWD/target/release/virtax-vmm
rounds=${1:-10}; shift
for n in $(seq "$rounds"); do for pages in ${*:-100 1000 10000}; do
    rewind/run cycle --pages "$pages" --rewinds 2 2>&1 | grep -aE '^mark|^marked' | sed 's/^mark: //; s/: 262144.*//' | tr '\n' ' ' | sed "s/^/pages=$pages /"; echo
done; done
