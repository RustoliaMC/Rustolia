#!/usr/bin/env bash
set -euo pipefail
CDPATH= cd "$(dirname "$0")/.."

usage() {
    cat <<'EOF'
Usage: scripts/start-rustolia.sh [--refresh] [--prepare-only] [--] [root]
Start the Rust server in Rustolia-server or the given directory.
Relative paths start at the checkout root. Absolute paths work too.
Missing or outdated snapshots need JDK 25. --refresh exports all snapshots.
--prepare-only prepares the data and exits without starting the server.
EOF
}

refresh=false
prepare_only=false
while (( $# )); do
    case $1 in
        --refresh) refresh=true; shift ;;
        --prepare-only) prepare_only=true; shift ;;
        -h|--help) usage; exit 0 ;;
        --) shift; break ;;
        -*) usage >&2; exit 2 ;;
        *) break ;;
    esac
done
if (( $# > 1 )) || [[ $prepare_only == true && $# -gt 0 ]]; then
    usage >&2
    exit 2
fi

if ! command -v cargo >/dev/null && [[ -f "$HOME/.cargo/env" ]]; then
    source "$HOME/.cargo/env"
fi
if ! command -v cargo >/dev/null; then
    echo "Install Rust with Cargo before starting Rustolia." >&2
    exit 1
fi

source scripts/rustolia-snapshots.sh

scripts=()
tasks=()
snapshot() {
    if [[ $refresh == false ]] && compatible_snapshot "target/registry/$1" "$4" "${5:-}"; then
        return
    fi
    scripts+=(-I "parity/$2.gradle")
    tasks+=(":canvas-server:rustolia${3}Dump")
}

gameplay_snapshots snapshot
generation_snapshots snapshot

# Keep older complete caches usable without Java. Include map colors
# whenever preparing data or refreshing an existing color snapshot.
if (( ${#tasks[@]} )) || [[ $prepare_only == true || -e target/registry/map_colors.bin ]]; then
    map_color_snapshot snapshot
fi

if (( ${#tasks[@]} )); then
    echo "Preparing Rustolia snapshots using JDK 25..."
    if [[ -n "${JAVA_HOME:-}" ]]; then
        export PATH="$JAVA_HOME/bin:$PATH"
    fi
    if [[ ! -f paper-api/src/main/java/org/bukkit/Bukkit.java ||
          ! -f paper-server/src/main/java/org/bukkit/craftbukkit/CraftServer.java ||
          ! -f canvas-server/src/minecraft/java/net/minecraft/server/MinecraftServer.java ]]; then
        ./gradlew applyAllPatches
    fi
    ./gradlew --quiet --no-configuration-cache --no-parallel "${scripts[@]}" "${tasks[@]}"
fi

if [[ $prepare_only == true ]]; then
    echo "Rustolia snapshots are ready in target/registry."
    exit 0
fi
exec cargo run --locked --release -- server "${1-Rustolia-server}"
