#!/usr/bin/env bash
set -euo pipefail

usage() {
    printf '%s\n' 'Usage: bash parity/plugins/launch.sh [--seed integer] --plugin path/to/trusted.jar [--plugin path/to/other.jar ...]' \
        '       bash parity/plugins/launch.sh [--seed integer] --fixture' \
        'Only use JARs you trust. Plugins have your full JVM and operating-system permissions.' \
        'A fresh loopback session starts under target/plugin-host/. Supply --seed for generated worlds. Type stop or send EOF to exit.'
}

root=$(cd "$(dirname "$0")/../.." && pwd -P)
plugins=()
fixture=false
seed=
while (( $# )); do
    case "$1" in
        --help|-h) usage; exit 0 ;;
        --fixture) fixture=true; shift ;;
        --seed)
            if [[ -n "$seed" || ! ${2:-} =~ ^-?[0-9]+$ ]]; then usage >&2; exit 2; fi
            seed=$2
            shift 2 ;;
        --plugin)
            if (( $# < 2 )) || [[ ! -f "$2" ]]; then
                echo "Expected a local plugin JAR after --plugin" >&2
                exit 2
            fi
            case "$2" in
                /*) plugins+=("$2") ;;
                *) plugins+=("$PWD/$2") ;;
            esac
            shift 2 ;;
        *) usage >&2; exit 2 ;;
    esac
done
if [[ "$fixture" == true ]]; then
    if (( ${#plugins[@]} )); then usage >&2; exit 2; fi
    # Deliberately supply the dependent first.
    plugins=("$root/canvas-server/build/rustolia/jars/demo.jar" "$root/canvas-server/build/rustolia/jars/foundation.jar")
elif (( ! ${#plugins[@]} )); then
    usage >&2
    exit 2
fi
if [[ -n "${RUSTOLIA_PLUGIN_CONFIG:-}" && "$RUSTOLIA_PLUGIN_CONFIG" != /* ]]; then
    export RUSTOLIA_PLUGIN_CONFIG="$PWD/$RUSTOLIA_PLUGIN_CONFIG"
fi
cd "$root"
if [[ -n "${JAVA_HOME:-}" ]]; then export PATH="$JAVA_HOME/bin:$PATH"; fi
case "$(uname -s)" in
    Linux) extension=so ;;
    Darwin) extension=dylib ;;
    *) echo 'Use Linux or macOS for the JVM host.' >&2; exit 1 ;;
esac
echo 'Local plugins run with your full permissions. Use trusted JARs only.' >&2
cargo build --locked -p rustolia-jvm </dev/null
native="$(cd "${CARGO_TARGET_DIR:-target}/debug" && pwd -P)/librustolia_jvm.$extension"
source scripts/rustolia-snapshots.sh
inputs=()
scripts=(-I parity/plugins/trace.gradle)
tasks=()
snapshot() {
    inputs+=("target/registry/$1")
    if ! compatible_snapshot "target/registry/$1" "$4" "${5:-}"; then
        scripts+=(-I "parity/$2.gradle")
        tasks+=(":canvas-server:rustolia${3}Dump")
    fi
}
gameplay_snapshots snapshot
map_color_snapshot snapshot
unset RUSTOLIA_PLUGIN_SEED
if [[ -n "$seed" ]]; then
    generation_snapshots snapshot
    export RUSTOLIA_PLUGIN_SEED="$seed"
fi

parent="${RUSTOLIA_PLUGIN_TMPDIR:-$root/target/plugin-host}"
mkdir -p "$parent"
session=$(mktemp -d "$(cd "$parent" && pwd -P)/session.XXXXXXXX")
export RUSTOLIA_PLUGIN_SAVE="$session/world"
mkdir "$RUSTOLIA_PLUGIN_SAVE" "$session/plugins"
echo "RUSTOLIA SESSION $session"
# Batch missing exports, the host classpath and any fixture JARs.
tasks+=(:canvas-server:rustoliaLauncher)
if [[ "$fixture" == true ]]; then
    tasks+=(:canvas-server:rustoliaFoundationJar :canvas-server:rustoliaDemoJar)
fi
./gradlew --quiet --console=plain --no-configuration-cache --no-parallel "${scripts[@]}" \
    "-PrustoliaHostOptions=$session/jvm.args" "${tasks[@]}" </dev/null

# Load only this session's snapshots from the JVM working directory.
mkdir -p "$session/target/registry"
cp "${inputs[@]}" "$session/target/registry/"
export RUSTOLIA_PLUGIN_REGISTRY="$session/target/registry/vanilla.bin"
export RUSTOLIA_PLUGIN_GAMEPLAY=1
cd "$session"
exec java @jvm.args PluginLauncher "$native" "${plugins[@]}"
