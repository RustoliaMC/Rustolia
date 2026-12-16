#!/usr/bin/env bash
set -euo pipefail

usage() {
    printf '%s\n' 'Usage: bash parity/plugins/launch.sh [--seed integer] --plugin path/to/trusted.jar [--plugin path/to/other.jar ...]' \
        '       bash parity/plugins/launch.sh [--seed integer] --fixture' \
        'Only use JARs you trust. Plugins have your full JVM and operating-system permissions.' \
        'A fresh loopback session starts under target/plugin-host/. Supply --seed for generated worlds. Type stop or send EOF to exit.'
}

launcher_dir=$(cd "$(dirname "$0")" && pwd -P)
root=$(cd "$launcher_dir/../.." && pwd -P)
host_dir=${RUSTOLIA_PLUGIN_HOST_DIR:-$launcher_dir}
if [[ -d "$host_dir" ]]; then host_dir=$(cd "$host_dir" && pwd -P); fi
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
if [[ -n "${RUSTOLIA_DATA_DIR:-}" && "$RUSTOLIA_DATA_DIR" != /* ]]; then
    export RUSTOLIA_DATA_DIR="$PWD/$RUSTOLIA_DATA_DIR"
fi
if [[ -n "${JAVA_HOME:-}" ]]; then export PATH="$JAVA_HOME/bin:$PATH"; fi
case "$(uname -s)" in
    Linux) extension=so ;;
    Darwin) extension=dylib ;;
    *) echo 'Use Linux or macOS for the JVM host.' >&2; exit 1 ;;
esac
echo 'Local plugins run with your full permissions. Use trusted JARs only.' >&2
if [[ ! -f "$host_dir/librustolia_jvm.$extension" ]]; then host_dir=$launcher_dir; fi
native="$host_dir/librustolia_jvm.$extension"
if [[ "$fixture" == false && -f "$native" ]]; then
    # Bundled JVM distributions ship the host classes and runtime dependencies
    # as JARs here or under lib/. An optional argfile supplies extra JVM options.
    if [[ -z "${RUSTOLIA_PLUGIN_REGISTRY:-}" ]]; then
        for data in "${RUSTOLIA_DATA_DIR:-$host_dir/../data}" "$host_dir/../data" "$host_dir/../target" "$PWD/target"; do
            for snapshots in "$data" "$data/registry"; do
                if [[ -f "$snapshots/vanilla.bin" ]]; then
                    export RUSTOLIA_PLUGIN_REGISTRY="$(cd "$snapshots" && pwd -P)/vanilla.bin"
                    break 2
                fi
            done
        done
    fi
    : "${RUSTOLIA_PLUGIN_REGISTRY:?Cannot find vanilla.bin for the packaged plugin host}"
    export RUSTOLIA_DATA_DIR="${RUSTOLIA_DATA_DIR:-$(dirname "$RUSTOLIA_PLUGIN_REGISTRY")}"
    export RUSTOLIA_PLUGIN_GAMEPLAY=1
    parent="${RUSTOLIA_PLUGIN_TMPDIR:-${TMPDIR:-/tmp}/rustolia-plugin-host}"
    mkdir -p "$parent"
    session=$(mktemp -d "$(cd "$parent" && pwd -P)/session.XXXXXXXX")
    export RUSTOLIA_PLUGIN_SAVE="$session/world"
    mkdir "$RUSTOLIA_PLUGIN_SAVE" "$session/plugins"
    echo "RUSTOLIA SESSION $session"
    if [[ -f "$host_dir/classpath.txt" ]]; then
        classpath=
        while IFS= read -r entry; do
            [[ -n "$entry" ]] || continue
            if [[ "$entry" == /* || "$entry" == *..* || ! -f "$host_dir/$entry" ]]; then
                echo "Invalid or missing classpath entry in $host_dir/classpath.txt: $entry" >&2
                exit 1
            fi
            classpath="${classpath:+${classpath}:}$host_dir/$entry"
        done < "$host_dir/classpath.txt"
    else
        classpath="$host_dir/*:$host_dir/lib/*"
    fi
    options=(--enable-native-access=ALL-UNNAMED -cp "$classpath")
    if [[ -f "$host_dir/agent.txt" ]]; then
        agent_name=$(cat "$host_dir/agent.txt")
        if [[ "$agent_name" != *.jar || "$agent_name" == */* || ! -f "$host_dir/lib/$agent_name" ]]; then
            echo "Invalid or missing JVM agent named by $host_dir/agent.txt" >&2
            exit 1
        fi
        options+=("-javaagent:$host_dir/lib/$agent_name")
    elif [[ ! -f "$host_dir/jvm.args" ]]; then
        for agent in "$host_dir"/mockito-core-*.jar "$host_dir"/lib/mockito-core-*.jar; do
            if [[ -f "$agent" ]]; then options+=("-javaagent:$agent"); break; fi
        done
    fi
    if [[ -f "$host_dir/jvm.args" ]]; then
        options+=("@$host_dir/jvm.args")
    fi
    unset RUSTOLIA_PLUGIN_SEED
    if [[ -n "$seed" ]]; then export RUSTOLIA_PLUGIN_SEED="$seed"; fi
    cd "$session"
    exec java "${options[@]}" PluginLauncher "$native" "${plugins[@]}"
fi
if [[ ! -f "$root/gradlew" ]]; then
    echo "Cannot find packaged JVM host library: $native" >&2
    exit 1
fi
cd "$root"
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
    export RUSTOLIA_PLUGIN_SEED="$seed"
fi
if [[ -n "$seed" || -n "${RUSTOLIA_PLUGIN_SERVER_ROOT:-}" ]]; then
    generation_snapshots snapshot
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
