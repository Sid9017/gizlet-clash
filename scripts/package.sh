#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
target=aarch64-unknown-linux-gnu
if [[ $# -gt 1 || ( $# == 1 && $1 != "$target" ) ]]; then
    printf 'Usage: scripts/dev.sh package [%s]\n' "$target" >&2
    exit 2
fi
python=${PYTHON:-python3}
"$python" -I -c 'import sys; sys.version_info >= (3, 11) or sys.exit("Packaging requires Python 3.11+ (set PYTHON)")'

# The settings UI loads runtime 1 raylib dynamically. No host raylib or sysroot is linked.
if [[ $(rustc -vV) != *"host: $target"* && -z ${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER:-} ]]; then
    if ! command -v zig >/dev/null; then
        printf '%s\n' 'Cross-linking needs Zig 0.15.2 or CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER.' >&2
        exit 1
    fi
    export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$PWD/scripts/zig-cc"
fi
cargo build --locked --release --bins --target "$target"
exec "$python" -I scripts/pack.py "$target"
