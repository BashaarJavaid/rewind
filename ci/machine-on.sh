#!/bin/bash
# Swaps the VMM binary FILE into the Virtax that setup-host.sh installed here, starts one machine and proves that the
# machine runs on that binary: every VMM process on this host must have FILE's sha256, and FILE must not be the stock one.
#   ci/machine-on.sh FILE
# The machine has no net, so nothing in it reaches the outside.
set -euo pipefail

[ $# -eq 1 ] || { echo "usage: ci/machine-on.sh FILE" >&2; exit 2; }
sum() { sudo sha256sum "$1" | cut -d' ' -f1; }
ours=$(sum "$1")
stock=$(sum /usr/local/lib/virtax-stock/virtax-vmm)
echo "machine-on: stock VMM $stock"
echo "machine-on: our VMM   $ours"
[ "$ours" != "$stock" ] || { echo "machine-on: $1 is the stock VMM: this would prove nothing" >&2; exit 1; }

"$(dirname "$0")/setup-host.sh" vmm "$1"
. ~/cluster/env

disk=$(vx disk from-image docker.io/library/alpine:3.22 --json | jq -r .id)
vx disk wait "$disk"
machine=$(vx machine create "$disk" --wait --json -- sleep infinity | jq -r .id)
said=$(vx machine exec "$machine" -- uname -a)
phase=$(vx machine list --json | jq -r --arg id "$machine" '.machines[] | select(.id == $id) | .phase')

pids=$(pgrep -x virtax-vmm)
for pid in $pids; do
    running=$(sum "/proc/$pid/exe")
    echo "machine-on: VMM process $pid runs $running"
    [ "$running" = "$ours" ] || { echo "machine-on: process $pid is not our VMM" >&2; exit 1; }
done
echo "machine-on: inside the machine: $said"
[ "$phase" = running ] || { echo "machine-on: machine $machine is $phase, not running" >&2; exit 1; }
echo "machine-on: PASS: machine $machine is $phase on our VMM build $ours"

vx machine stop "$machine" --wait
vx machine remove "$machine" --disks all
