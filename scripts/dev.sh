#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
mode=${1:-}
if [[ $# -gt 0 ]]; then shift; fi

case "$mode" in
    build) exec cargo build --locked "$@" ;;
    test) exec cargo test --locked "$@" ;;
    run)
        # The settings client can start the service binary next to it.
        export CLASH_DEV_DIR=${CLASH_DEV_DIR:-"$PWD/state"}
        if [[ $CLASH_DEV_DIR != /* || ${CLASH_CORE:-} != /* || ! -f $CLASH_CORE || ! -x $CLASH_CORE ]]; then
            printf '%s\n' 'Set CLASH_CORE to an absolute path to a host Mihomo binary. CLASH_DEV_DIR must also be absolute.' >&2
            exit 2
        fi
        unset GIZLET_SERVICE_ID
        cargo build --locked --bins
        exec cargo run --locked --bin clash-settings -- "$@"
        ;;
    package) exec bash scripts/package.sh "$@" ;;
    *)
        printf '%s\n' 'Usage: scripts/dev.sh {run|build|test|package} [arguments]' >&2
        exit 2
        ;;
esac
