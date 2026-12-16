#!/usr/bin/env bash
set -euo pipefail

usage() {
    printf '%s\n' 'Usage: scripts/verify-drag-and-drop.sh [--profile release|debug] [--keep]' \
        'Build and verify on Linux with Bubblewrap, Python 3 and JAVA_HOME set to a JDK 25.' \
        'Keep the server directories and logs with --keep. Failures always preserve them.'
}

profile=release
keep=false
while (( $# )); do
    case $1 in
        --profile)
            case ${2:-} in
                release|debug) profile=$2 ;;
                *) usage >&2; exit 2 ;;
            esac
            shift 2 ;;
        --keep) keep=true; shift ;;
        --help|-h) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
done

root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd -P)
: "${JAVA_HOME:?Set JAVA_HOME to a JDK 25 installation}"
JAVA_HOME=$(cd "$JAVA_HOME" && pwd -P)
export JAVA_HOME
export PATH="$JAVA_HOME/bin:$PATH"
java_version=$("$JAVA_HOME/bin/javac" -version)
if [[ ! $java_version =~ ^javac\ 25(\.|$) ]]; then
    printf 'Expected JDK 25, got %s\n' "$java_version" >&2
    exit 2
fi

if ! command -v bwrap >/dev/null; then
    printf 'Bubblewrap (bwrap) is required to hide the checkout from the server.\n' >&2
    exit 2
fi

work=$(mktemp -d /tmp/rustolia-drag-and-drop.XXXXXXXX)
cleanup() {
    if [[ $1 != 0 || $keep == true ]]; then
        printf 'Acceptance artifacts: %s\n' "$work" >&2
    else
        rm -rf -- "$work"
    fi
}
trap 'cleanup "$?"' EXIT

export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-3}
export CARGO_PROFILE_DEV_DEBUG=${CARGO_PROFILE_DEV_DEBUG:-0}
export CARGO_PROFILE_TEST_DEBUG=${CARGO_PROFILE_TEST_DEBUG:-0}
export RUST_TEST_THREADS=${RUST_TEST_THREADS:-1}
bash "$root/scripts/package-rustolia.sh" --profile "$profile" --out "$work/bundle"
python3 "$root/tests/drag_and_drop/acceptance.py" "$work" "$root" "$JAVA_HOME"
