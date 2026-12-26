#!/bin/bash
# Prints what this Linux machine offers for Virtax's requirements: kernel, KVM, module build, room. Changes nothing.
set -uo pipefail

kernel=$(uname -r)
config=/lib/modules/$kernel/build/include/config/auto.conf
[ -f "$config" ] || config=/boot/config-$kernel

echo "os:             $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "runner image:   ${ImageOS:-none} ${ImageVersion:-}"
echo "kernel:         $kernel (Virtax's module needs 6.17 or later)"
echo "virtualization: $(systemd-detect-virt) (anything but none: KVM here is nested)"
echo "cpu:            $(nproc) x $(sed -n 's/^model name.*: //p' /proc/cpuinfo | head -n 1)"
echo "cpu flags:      $(grep -m 1 ^flags /proc/cpuinfo | tr ' ' '\n' | grep -xE 'vmx|svm|npt|ept|tsc_scale|tsc_scaling|vnmi|vgif|avic' | xargs)"
echo "/dev/kvm:       $(ls -l /dev/kvm 2>&1)"
for module in kvm_intel kvm_amd; do
    [ ! -d /sys/module/$module ] || echo "$module:      nested=$(cat /sys/module/$module/parameters/nested)"
done
echo "clocksource:    $(cat /sys/devices/system/clocksource/clocksource0/current_clocksource)"
echo "headers in apt: $(apt-cache policy "linux-headers-$kernel" | sed -n 's/^ *Candidate: //p')"
echo "kernel config ($config):"
sudo grep -E '^CONFIG_(MAPPING_DIRTY_HELPERS|CC_VERSION_TEXT|MODVERSIONS|MODULE_SIG_FORCE|KVM_ASYNC_PF)=' "$config" | sed 's/^/    /'
echo "secure boot:    $(mokutil --sb-state 2>&1 | head -n 1)"
echo "lockdown:       $(sudo cat /sys/kernel/security/lockdown 2>&1)"
free -h
df -h / /mnt
