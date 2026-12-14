#!/usr/bin/env bash
# Only loopback and synthetic uplinks exist inside this disposable container.
set -euo pipefail
cd "$(dirname "$0")/.."
image=${TUN_TEST_IMAGE:-gizlet-tun-check:local}
if ! docker image inspect "$image" >/dev/null 2>&1; then
    docker build --platform=linux/arm64 -t "$image" - < tests/tun.Dockerfile
fi
service=${CLASH_TEST_SERVICE:-"$PWD/target/aarch64-unknown-linux-gnu/release/clash-service"}
core=${CLASH_TEST_CORE:?Set CLASH_TEST_CORE to the Linux ARM64 Mihomo executable}
[[ -f $service && -f $core && $service == /* && $core == /* ]]
docker run --pull=never --platform=linux/arm64 --rm --network=none --read-only --init \
    --security-opt=no-new-privileges --cap-drop=ALL --cap-add=NET_ADMIN \
    --cap-add=SETUID --cap-add=SETGID --cap-add=SETPCAP --cap-add=CHOWN \
    --cap-add=DAC_OVERRIDE --cap-add=KILL --cap-add=SYS_CHROOT --cap-add=NET_BIND_SERVICE \
    --device=/dev/net/tun --dns=127.0.0.53 --sysctl net.ipv4.conf.default.route_localnet=1 \
    --tmpfs=/work:rw,noexec,nosuid,size=64m --tmpfs=/run:rw,noexec,nosuid,size=4m \
    --mount "type=bind,src=$service,dst=/opt/bin/clash-service,readonly" \
    --mount "type=bind,src=$core,dst=/opt/bin/mihomo,readonly" \
    --mount "type=bind,src=$PWD/tests/tun.py,dst=/opt/tun.py,readonly" \
    "$image" python3 -I -u /opt/tun.py
