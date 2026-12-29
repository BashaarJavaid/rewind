# How to run it

You need an x86-64 host, Ubuntu 24.04, Linux 6.17 or later, `/dev/kvm`, `sudo` without a password, and 32 GiB free. With less free than 20 GiB or 2% of the disk, whichever is more, [Virtax's storage server holds disk writes back](https://github.com/boxd-sh/virtax/blob/v0.1.21/worker/storage/src/vhost/room.rs#L46-L57). Use a machine you can throw away: this installs Virtax and never takes it out, and the tests load machines of their own. No test machine has a network device.

**Take an AMD processor if you can:** this page was followed, and Rewind measured, on AMD only. On Intel, rewinds were exact on one nested host, with [gaps](docs/DETAILS.md#limits): `rewind/check` says there that `refusals` failed, as three of them could not be brought about, and step 4 was not run.

All of it takes about 1.5 hours, 2 with `rewind/check` in the other mode too, and 20 GiB of disk. The times here are guidance, not measurements: seen once, on a clean virtual machine with 8 processors. The host-module target in step 3, and nothing else, needs `docker`, usable without `sudo`.

**1. The host, and Virtax with the patches**

```sh
git clone https://github.com/BashaarJavaid/rewind && cd rewind
ci/setup-host.sh                        # upstream's toolchain, and stock Virtax v0.1.21 as a one-server cluster
. ~/cluster/env                         # again in every new shell, then `cd` to work/run: cargo, and the API's address and key
git clone -q --depth 1 --branch v0.1.21 https://github.com/boxd-sh/virtax work/run
patches/apply.sh work/run
cp -r rewind fuzz harness targets view work/run/
mkdir work/run/ci && cp -r ci/measure work/run/ci/
cp ci/setup-host.sh ~/
cd work/run                             # everything below runs from here
worker/vmm/try/guest ~/virtax-try       # a small guest, by upstream's own script
vx disk from-image docker.io/library/alpine:3.22 --name boot --json | jq -r .id >~/boot.disk
vx disk wait "$(cat ~/boot.disk)"       # for the machines of steps 3 and 4
```

**2. The proof**

```sh
rewind/run cycle --pages 1000 --rewinds 1000 --hash     # one machine; wants "1000/1000 exact"; first builds for 3 minutes and prints nothing
# The first control builds a VMM within its 300 s. A slower host may not manage, and says "NOT TOLD" for that alone: run it again.
rewind/controls                                         # wants "every control was told"
rewind/check                                            # all suites, expected to pass on AMD (on Intel `refusals` fails); 25 minutes, and each prints as it ends; COPY_BACK=1 for the other mode
```

**3. The fuzz loop**

```sh
# From the repository and not from work/run: it builds harness/ where it is, and cargo refuses that inside of Virtax's
# workspace, of which harness/ is no member. The other commands build copies outside, or crates with a workspace of their own.
# It is good if it ends with "valkey: built 9.2.2"; "googletest not found" on the way is harmless, here and in build-stock.
(cd ../.. && targets/valkey/build ~/targets/valkey)
cargo build --release --package virtax-vmm
# --dir is a new directory each time; it belongs to root, so remove an old one with sudo. The oracle looks at 1 rewind in 1000; with --check 1, at all.
fuzz/bin/run rewind ~/targets/valkey /usr/share/virtax/guest/bzImage \
    --dir ~/campaign --seeds targets/valkey/seeds --seconds 60          # --copy-back for the other mode
fuzz/bin/build-stock ~/targets/valkey-stock
# against stock Virtax, with coverage steering off; 16 minutes
fuzz/bin/bench ~/targets/valkey ~/targets/valkey-stock /usr/share/virtax/guest/bzImage targets/valkey/seeds
fuzz/bin/check                          # the fuzzer's own proof: a crash, a hang and a panic put back, and its controls
```

Virtax's host module as the target, and then a copy of it with [a bug we planted](targets/module/planted.patch), which the last line finds from the seeds:

```sh
(cd ../.. && targets/kernel/build work/run ~/targets/module)            # needs docker; 7 minutes
fuzz/bin/run rewind ~/targets/module ~/targets/module/bzImage --dir ~/campaign-module --seeds targets/module/seeds --seconds 60
mkdir -p ~/targets/module-planted
(cd ../.. && targets/module/build work/run ~/targets/module/linux-6.18.66 ~/targets/module-planted planted)
fuzz/bin/run rewind ~/targets/module-planted ~/targets/module/bzImage --dir ~/campaign-planted --seeds targets/module/seeds --seconds 480 --until-crash
```

**4. `vx machine rewind`.** This puts the patched worker, control node and VMM in place of the installed ones, measures, and puts the release's back.

```sh
./setup --go-modules
ci/measure/build programs ~/programs
ci/measure/public ~/programs
```

The same by hand, once `ci/measure/public` ran to its end: that run keeps the release's worker and control node, which the last line here puts back.

```sh
# Paste it as one block. If your terminal has no bracketed paste, go line by line: sudo swallows what is pasted after it.
# If it prints "the worker is not serving", stop: the pasted lines after it still run, but what they print does not count.
for unit in worker control; do
    sudo systemctl stop virtax-$unit
    sudo install -m 755 ~/programs/virtax-$unit /usr/local/bin/virtax-$unit
    sudo systemctl start virtax-$unit
done
until vx machine list >/dev/null 2>&1; do sleep 1; done
~/setup-host.sh vmm ~/programs/virtax-vmm
# The worker opens its DNS socket, port 53, in the last step of its start. `vx node list` can say "alive" with no worker running.
timeout 60 sh -c 'until sudo ss -ltnpH "sport = :53" | grep -q "pid=$(systemctl show -p MainPID --value virtax-worker),"; do sleep 1; done' || { echo "the worker is not serving: see systemctl status virtax-worker" >&2; false; }
disk=$(vx disk copy "$(cat ~/boot.disk)" --json | jq -r .id) && vx disk wait $disk
machine=$(vx machine create $disk --label rewind=true --wait --json -- sleep infinity | jq -r .id)
# Nothing may use the disk after the mark: what will run is read first, and the root is made read-only.
vx machine exec $machine -- sh -c 'sync; mount -o remount,ro /; cat /bin/busybox /lib/* >/dev/null 2>&1'
sleep 1                                                 # a mark is refused for a moment after an exec
~/programs/vx machine mark $machine --hash
~/programs/vx machine rewind $machine --hash            # the five hashes are the mark's
vx machine stop $machine --wait                         # the VMM is not swapped while a machine runs
vx machine remove $machine --disks all
ci/measure/public restore                               # stock Virtax again, not a host without Virtax
```

**5. The rest**

```sh
harness/amb/run check                                   # guess and fail, and what is refused
view/run check                                          # the page view against a program that writes a known number of pages
mkdir -p ~/pictures && TARGET=~/targets/valkey view/run show --request "SET greeting hello" --out ~/pictures
```

Points as corpus needs the patched programs in place again: paste step 4's by-hand block down to the `timeout 60` line first. Then, about 8 minutes:

```sh
(cd ../.. && targets/valkey/build ~/targets/valkey-planted planted)
fuzz/points/fuzz build && fuzz/points/scenario ~/targets/valkey-planted
ci/measure/public restore
```

The first lines of each script say what else it takes. [CI](.github/workflows/ci.yml) runs on each push to `main`: the fuzzer core's formatting, lints and tests; the tables of `MEASUREMENTS.md` and the chart, made again from the logs with no byte changed; all patches applied and compiled, with our tools, and those of their tests that need no machine; and, on a hosted runner with nested KVM, an install of stock Virtax, a build of the patched VMM, one machine on that VMM under the stock worker, upstream's own `frozen.rs` test on it, and two suites of `rewind/check`: `loop` in both modes, and `controls`. The other suites, `vx machine rewind` and the patched host module are not run there.
