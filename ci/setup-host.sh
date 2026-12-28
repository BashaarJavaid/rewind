#!/bin/bash
# Prepares a Linux x86-64 host (Ubuntu 24.04, kernel 6.17+, KVM, passwordless sudo) for Rewind.
# Runs ON the host, from any directory, and may be run again:
#   setup-host.sh tools     kernel headers, upstream's pinned toolchain, pristine v0.1.21 source in ~/virtax
#   setup-host.sh virtax    stock Virtax v0.1.21 as a one-server cluster, state in ~/cluster
#   setup-host.sh           both
#   setup-host.sh vmm FILE  new machines run on this VMM binary; `vmm stock` puts the stock one back
set -euo pipefail

version=0.1.21
commit=defc4b89c7bf02fb8206424f1e828d8444fabe9f
source=$HOME/virtax
cluster=$HOME/cluster
releases=https://storage.googleapis.com/virtax-releases
export DEBIAN_FRONTEND=noninteractive

say() { printf 'setup-host: %s\n' "$*"; }

headers() {
    say "dkms, jq and the headers of $(uname -r)"
    sudo apt-get -o DPkg::Lock::Timeout=300 update -qq
    sudo apt-get -o DPkg::Lock::Timeout=300 install -y -qq dkms jq git curl "linux-headers-$(uname -r)" >/dev/null
}

tools() {
    headers
    if [ ! -d "$source" ]; then
        git -c advice.detachedHead=false clone -q --depth 1 --branch "v$version" https://github.com/boxd-sh/virtax "$source"
    fi
    [ "$(git -C "$source" rev-parse HEAD)" = "$commit" ] || { say "$source is not v$version"; exit 1; }
    # Upstream's own pinned setup, in the form its release build uses. The Go modules are for worker/images only.
    say "upstream's toolchain"
    "$source/setup" --release --without-go-modules
    # AddressSanitizer's runtime, for targets/valkey/build, from the apt.llvm.org source that setup added.
    sudo apt-get -o DPkg::Lock::Timeout=300 install -y -qq libclang-rt-22-dev >/dev/null
}

# virtax-install reaches every host over SSH, this one too: an sshd on loopback only, for this user's own key.
loopback_ssh() {
    mkdir -p -m 700 ~/.ssh
    [ -f ~/.ssh/virtax-self ] || ssh-keygen -q -t ed25519 -N '' -C virtax-self -f ~/.ssh/virtax-self
    [ -f ~/.ssh/virtax-self-host ] || ssh-keygen -q -t ed25519 -N '' -C virtax-self-host -f ~/.ssh/virtax-self-host
    cat >~/.ssh/virtax-self-sshd <<CONFIG
ListenAddress 127.0.0.1:2222
HostKey $HOME/.ssh/virtax-self-host
AuthorizedKeysFile $HOME/.ssh/virtax-self.pub
PasswordAuthentication no
KbdInteractiveAuthentication no
UsePAM yes
AllowUsers $USER
PidFile none
CONFIG
    if ! grep -qx 'Host virtax-self' ~/.ssh/config 2>/dev/null; then
        cat >>~/.ssh/config <<CONFIG
Host virtax-self
    HostName 127.0.0.1
    Port 2222
    User $USER
    IdentityFile ~/.ssh/virtax-self
    IdentitiesOnly yes
    StrictHostKeyChecking accept-new
CONFIG
    fi
    ssh -o BatchMode=yes virtax-self true 2>/dev/null && return
    sudo mkdir -p /run/sshd
    sudo systemctl reset-failed virtax-self-sshd 2>/dev/null || true
    sudo systemd-run --quiet --unit virtax-self-sshd /usr/sbin/sshd -D -f "$HOME/.ssh/virtax-self-sshd"
    sleep 1
    ssh -o BatchMode=yes virtax-self true
}

virtax() {
    headers
    loopback_ssh
    mkdir -p "$cluster"
    cd "$cluster"
    say "virtax-install and vx $version"
    curl -fsSL "$releases/install-virtax-install.sh" | VIRTAX_VERSION=$version sh >/dev/null
    curl -fsSL "$releases/install-vx.sh" | VIRTAX_VERSION=$version sh >/dev/null
    if [ ! -f cluster.toml ]; then
        local card address
        read -r card address < <(ip -4 route get 1.1.1.1 | sed -n 's/.* dev \([^ ]*\) .*src \([^ ]*\).*/\1 \2/p')
        ./virtax-install init --example single-node
        sed -i -e "s/^version = \"latest\"/version = \"$version\"/" \
            -e "s/^ssh = .*/ssh = \"virtax-self\"/" \
            -e "s/^outside = .*/outside = \"$card\"/" \
            -e "/^#/!s/192\.0\.2\.10/$address/g" cluster.toml
    fi
    ./virtax-install up cluster.toml
    # Kept once, straight from the release, for `vmm stock`.
    [ -f /usr/local/lib/virtax-stock/virtax-vmm ] || sudo install -D -m 755 /usr/local/bin/virtax-vmm /usr/local/lib/virtax-stock/virtax-vmm
    local address
    address=$(sed -n 's/^at = "\(.*\)"/\1/p' cluster.toml)
    printf 'export VIRTAX_API=%s\nexport VIRTAX_API_KEY="$(cat %s/.virtax-state/api-key)"\nexport PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"\n' \
        "$address" "$cluster" >env
    . ./env
    vx node list
}

# The worker keeps spare VMMs started ahead and takes them in again after a restart (worker/bin/src/work.rs:3917,
# 5443, 6474), so a new binary alone does not reach the next machines: the old processes are ended too.
vmm() {
    local file=$1 kept=/usr/local/lib/virtax-stock/virtax-vmm installed=/usr/local/bin/virtax-vmm running
    [ "$file" != stock ] || file=$kept
    [ -x "$file" ] || { say "$file is not a program"; exit 1; }
    . "$cluster/env"
    running=$(vx machine list --json | jq -r '.machines[] | select(.phase != "stopped" and .phase != "hibernated") | .id')
    [ -z "$running" ] || { say "stop these machines first: $running"; exit 1; }
    sudo systemctl stop virtax-worker
    sudo pkill -x virtax-vmm || true
    while pgrep -x virtax-vmm >/dev/null; do sleep 0.1; done
    sudo find /run/virtax/vmm -name 'vmm.*' -delete
    sudo install -m 755 "$file" "$installed.new"
    sudo mv -f "$installed.new" "$installed"
    sudo systemctl start virtax-worker
    say "$installed is now $(sha256sum "$installed" | cut -d' ' -f1) from $file"
}

case "${1:-all}" in
vmm) [ $# -eq 2 ] || { echo "usage: setup-host.sh vmm FILE|stock" >&2; exit 2; }; vmm "$2" ;;
tools) tools ;;
virtax) virtax ;;
all) tools; virtax ;;
*) echo "usage: setup-host.sh [tools | virtax | vmm FILE|stock]" >&2; exit 2 ;;
esac
say "done"
