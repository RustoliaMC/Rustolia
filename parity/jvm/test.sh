#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ -n "${JAVA_HOME:-}" ]]; then export PATH="$JAVA_HOME/bin:$PATH"; fi

api="${RUSTOLIA_CANVAS_API_CLASSES:-canvas-api/build/classes/java/main}"
if [[ ! -f "$api/io/canvasmc/canvas/region/RegionThreadingTickManager\$RegionHandle.class" ]]; then
    echo 'Build the Canvas API first with ./gradlew applyAllPatches and ./gradlew :canvas-api:classes' >&2
    exit 1
fi
case "$(uname -s)" in
    Linux) extension=so ;;
    Darwin) extension=dylib ;;
    *) echo 'Run this probe on Linux or macOS.' >&2; exit 1 ;;
esac

cargo build --locked -p rustolia-jvm
target="${CARGO_TARGET_DIR:-target}"
classes="$target/jvm-probe"
javac --release 25 -cp "$api" -d "$classes" parity/jvm/*.java parity/plugins/host/RustApiBridge.java
java --enable-native-access=ALL-UNNAMED -cp "$api:$classes" RegionHandleProbe \
    "$target/debug/librustolia_jvm.$extension"

# The full host probe uses a Canvas registry dump and absolute classpath
# entries for the precompiled Canvas server, its resources and Mockito.
if [[ -n "${RUSTOLIA_JVM_HOST_CLASSPATH:-}" ]]; then
    : "${RUSTOLIA_PLUGIN_REGISTRY:?Set the Canvas vanilla registry snapshot}"
    registry="$(realpath "$RUSTOLIA_PLUGIN_REGISTRY")"
    export RUSTOLIA_PLUGIN_REGISTRY="$registry"
    export RUSTOLIA_PLUGIN_TARGETING="$(realpath "${RUSTOLIA_PLUGIN_TARGETING:-$(dirname "$registry")/targets.bin}")"
    cargo test --locked -p rustolia-jvm active_plugin_abi_queries_read_the_joining_players_owner -- --ignored
    native="$(realpath "$target/debug/librustolia_jvm.$extension")"
    session=$(mktemp -d)
    host_pid=
    cleanup() {
        if [[ -n "$host_pid" ]]; then
            kill "$host_pid" 2>/dev/null || true
            wait "$host_pid" 2>/dev/null || true
        fi
        rm -rf -- "$session"
    }
    trap cleanup EXIT
    fixture=parity/plugins/fixture
    mkdir -p "$session"/{host,classes,base,paper,plugins,world}
    javac --release 25 -cp "$RUSTOLIA_JVM_HOST_CLASSPATH" -d "$session/host" \
        parity/plugins/host/*.java parity/play/LocalClient.java parity/registry/RegistryDump.java
    javac --release 25 -cp "$RUSTOLIA_JVM_HOST_CLASSPATH" -d "$session/classes" \
        "$fixture"/Bridge{Base,Paper}.java
    cp "$fixture/bridge-base.yml" "$session/base/plugin.yml"
    cp "$fixture/bridge-paper.yml" "$session/paper/paper-plugin.yml"
    jar --create --file "$session/base.jar" -C "$session/base" plugin.yml -C "$session/classes" fixture/BridgeBase.class
    jar --create --file "$session/paper.jar" -C "$session/paper" paper-plugin.yml \
        -C "$session/classes" fixture/BridgePaper.class -C "$session/classes" 'fixture/BridgePaper$Bootstrap.class'

    # Keep the console open until the player joins.
    mkfifo "$session/console"
    exec 3<>"$session/console"
    cp="$session/host:$RUSTOLIA_JVM_HOST_CLASSPATH"
    : >"$session/host.log"
    (
        cd "$session"
        unset RUSTOLIA_PLUGIN_GAMEPLAY RUSTOLIA_PLUGIN_SEED RUSTOLIA_PLUGIN_CONFIG
        export RUSTOLIA_PLUGIN_API_PROBE=1 RUSTOLIA_PLUGIN_SAVE="$session/world"
        exec java --enable-native-access=ALL-UNNAMED -cp "$cp" PluginLauncher \
            "$native" "$session/paper.jar" "$session/base.jar" <&3 >"$session/host.log" 2>&1
    ) &
    host_pid=$!
    port=
    for ((i=0; i<300; i++)); do
        port=$(sed -n 's/^RUSTOLIA READY 127\.0\.0\.1://p' "$session/host.log")
        if [[ -n "$port" ]] || ! kill -0 "$host_pid" 2>/dev/null; then break; fi
        sleep 0.1
    done
    if [[ -z "$port" ]] || ! (cd "$session" && java -cp "$cp" LiveApiProbe "$port"); then
        cat "$session/host.log" >&2
        exit 1
    fi
    for ((i=0; i<100; i++)); do
        if grep -q '^RUSTOLIA LIVE API VERIFIED$' "$session/host.log" || ! kill -0 "$host_pid" 2>/dev/null; then break; fi
        sleep 0.1
    done
    printf 'stop\n' >&3
    if ! wait "$host_pid" || ! grep -q 'Mixed Paper and Bukkit lifecycle verified' "$session/host.log" \
        || ! grep -q '^RUSTOLIA LIVE API VERIFIED$' "$session/host.log"; then
        cat "$session/host.log" >&2
        exit 1
    fi
    host_pid=
    echo 'Mixed Paper and Bukkit lifecycle and active-session API queries passed.'
fi
