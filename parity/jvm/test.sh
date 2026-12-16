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
    export RUSTOLIA_PLUGIN_FURNACES="$(realpath "${RUSTOLIA_PLUGIN_FURNACES:-$(dirname "$registry")/furnace.json}")"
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
    mkdir -p "$session"/{host,classes,base,paper}
    javac --release 25 -cp "$RUSTOLIA_JVM_HOST_CLASSPATH" -d "$session/host" \
        parity/plugins/host/*.java parity/play/LocalClient.java parity/registry/RegistryDump.java
    javac --release 25 -cp "$RUSTOLIA_JVM_HOST_CLASSPATH" -d "$session/classes" \
        "$fixture"/Bridge{Base,Paper}.java
    cp "$fixture/bridge-base.yml" "$session/base/plugin.yml"
    cp "$fixture/bridge-paper.yml" "$session/paper/paper-plugin.yml"
    jar --create --file "$session/base.jar" -C "$session/base" plugin.yml -C "$session/classes" fixture/BridgeBase.class
    jar --create --file "$session/paper.jar" -C "$session/paper" paper-plugin.yml \
        -C "$session/classes" fixture/BridgePaper.class -C "$session/classes" 'fixture/BridgePaper$Bootstrap.class'

    cp="$session/host:$RUSTOLIA_JVM_HOST_CLASSPATH"
    for flags in 1 2; do
        run="$session/config-$flags"
        mkdir -p "$run"/{config,world}
        if [[ "$flags" == 2 ]]; then
            cat >"$run/config/canvas-server.yml" <<'YAML'
cache-minecraft2-bukkit-entity-type-conversion: false
tile-entity-snapshot-creation: true
YAML
        fi
        # Keep the console open until both probe clients finish.
        mkfifo "$run/console"
        exec 3<>"$run/console"
        : >"$run/host.log"
        (
            cd "$run"
            unset RUSTOLIA_PLUGIN_GAMEPLAY RUSTOLIA_PLUGIN_SEED RUSTOLIA_PLUGIN_CONFIG
            export RUSTOLIA_PLUGIN_API_PROBE=1 RUSTOLIA_PLUGIN_SAVE="$run/world"
            exec java --enable-native-access=ALL-UNNAMED -Drustolia.probe.configFlags="$flags" \
                -cp "$cp" PluginLauncher "$native" "$session/paper.jar" "$session/base.jar" <&3 >"$run/host.log" 2>&1
        ) &
        host_pid=$!
        port=
        for ((i=0; i<300; i++)); do
            port=$(sed -n 's/^RUSTOLIA READY 127\.0\.0\.1://p' "$run/host.log")
            if [[ -n "$port" ]] || ! kill -0 "$host_pid" 2>/dev/null; then break; fi
            sleep 0.1
        done
        client_status=0
        if [[ -z "$port" ]] || ! (
            cd "$run"
            java -cp "$cp" LiveApiProbe "$port" setup && java -cp "$cp" LiveApiProbe "$port"
        ); then
            client_status=1
        fi
        printf 'stop\n' >&3
        if ! wait "$host_pid" || [[ "$client_status" != 0 ]] \
            || ! grep -q 'Mixed Paper and Bukkit lifecycle verified' "$run/host.log" \
            || ! grep -q '^RUSTOLIA LIVE API VERIFIED$' "$run/host.log"; then
            cat "$run/host.log" >&2
            exit 1
        fi
        host_pid=
        exec 3>&-
        echo "Mixed Paper and Bukkit lifecycle and active-session API passed with Canvas flags $flags."
    done
    run="$session/mounted-worlds"
    mkdir -p "$run"/{config,world,target}
    ln -s "$(realpath target/registry)" "$run/target/registry"
    if ! (
        cd "$run"
        unset RUSTOLIA_PLUGIN_GAMEPLAY RUSTOLIA_PLUGIN_CONFIG
        export RUSTOLIA_PLUGIN_API_PROBE=worlds RUSTOLIA_PLUGIN_SEED=-123456789 RUSTOLIA_PLUGIN_SAVE="$run/world"
        java --enable-native-access=ALL-UNNAMED -Drustolia.probe.configFlags=mounted \
            -cp "$cp" PluginLauncher "$native" "$session/paper.jar" "$session/base.jar"
    ) >"$run/host.log" 2>&1 || ! grep -q '^RUSTOLIA LIVE WORLD LIFECYCLE VERIFIED$' "$run/host.log"; then
        cat "$run/host.log" >&2
        exit 1
    fi
    echo "Mounted world unload, plugin chunk tickets and force-loads passed."

    export RUSTOLIA_PLUGIN_ADVANCEMENTS="$(realpath "${RUSTOLIA_PLUGIN_ADVANCEMENTS:-$(dirname "$registry")/advancements.json}")"
    run="$session/advancements"
    mkdir -p "$run"/{config,world}
    for reopen in false true; do
        if ! (
            cd "$run"
            unset RUSTOLIA_PLUGIN_GAMEPLAY RUSTOLIA_PLUGIN_SEED RUSTOLIA_PLUGIN_CONFIG
            export RUSTOLIA_PLUGIN_API_PROBE=advancements RUSTOLIA_PLUGIN_SAVE="$run/world"
            java --enable-native-access=ALL-UNNAMED -Drustolia.probe.advancementReopen="$reopen" \
                -cp "$cp" PluginLauncher "$native" "$session/paper.jar" "$session/base.jar"
        ) >"$run/host-$reopen.log" 2>&1 || ! grep -q "^RUSTOLIA LIVE ADVANCEMENTS AND ASYNC CHUNKS VERIFIED (reopen=$reopen)$" "$run/host-$reopen.log"; then
            cat "$run/host-$reopen.log" >&2
            exit 1
        fi
    done
    echo "Live Bukkit advancement events, TCP updates, async chunks and saved reopen passed."

    run="$session/player-storage"
    mkdir -p "$run"/{config,world}
    printf '%s\n' 'disable-criterion-trigger: true' >"$run/config/canvas-worlds.yml"
    export RUSTOLIA_PLUGIN_CRAFTING="$(realpath "${RUSTOLIA_PLUGIN_CRAFTING:-$(dirname "$registry")/crafting.json}")"
    for phase in 0 1 2; do
        if ! (
            cd "$run"
            unset RUSTOLIA_PLUGIN_GAMEPLAY RUSTOLIA_PLUGIN_SEED RUSTOLIA_PLUGIN_CONFIG
            export RUSTOLIA_PLUGIN_API_PROBE=player-storage RUSTOLIA_PLUGIN_SAVE="$run/world"
            java --enable-native-access=ALL-UNNAMED -Drustolia.probe.storagePhase="$phase" \
                -cp "$cp" PluginLauncher "$native" "$session/paper.jar" "$session/base.jar"
        ) >"$run/host-$phase.log" 2>&1 || ! grep -q "^RUSTOLIA LIVE RECIPE BOOK AND RESPAWN VERIFIED (phase=$phase)$" "$run/host-$phase.log"; then
            cat "$run/host-$phase.log" >&2
            exit 1
        fi
    done
    echo "Live Bukkit recipe discovery, TCP recipe packets and respawn location passed through two saved reopens."

fi
