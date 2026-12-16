#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: scripts/package-rustolia.sh [--out <dir>] [--profile release|debug]
                                  [--skip-build] [--no-plugin-host]

  --out <dir>         New or empty destination (default ./target/dist/rustolia)
  --profile <name>    Cargo profile (default release)
  --skip-build        Reuse the selected Cargo outputs, compatible snapshots,
                      and the export in canvas-server/build/rustolia/plugin-host
  --no-plugin-host    Omit the JVM host and use existing snapshots without Gradle
  --help, -h          Show this help

Snapshots are exported to the checkout's target/registry directory.
Copy the bundle contents into the server directory and run ./rustolia or ./start.sh.
EOF
}

die() {
    printf 'package-rustolia: %s\n' "$*" >&2
    exit 1
}

out=./target/dist/rustolia
profile=release
skip_build=false
plugin_host=true
while (( $# )); do
    case $1 in
        --out)
            [[ -n ${2:-} && $2 != --* ]] || die 'Expected a directory after --out.'
            out=$2
            shift 2
            ;;
        --profile)
            case ${2:-} in
                release|debug) profile=$2 ;;
                *) die 'Expected release or debug after --profile.' ;;
            esac
            shift 2
            ;;
        --skip-build) skip_build=true; shift ;;
        --no-plugin-host) plugin_host=false; shift ;;
        --help|-h) usage; exit 0 ;;
        *) usage >&2; die "Unknown argument $1." ;;
    esac
done

root=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd -P)
[[ $out == /* ]] || out="$PWD/$out"
while [[ $out != / && $out == */ ]]; do out=${out%/}; done
if [[ -L "$out" || ( -e "$out" && ! -d "$out" ) ]]; then
    die "Expected a new or empty directory at $out."
fi
if [[ -d "$out" && -n $(ls -A -- "$out") ]]; then
    die "Expected an empty directory at $out."
fi

if [[ -n ${CARGO_TARGET_DIR:-} && $CARGO_TARGET_DIR != /* ]]; then
    export CARGO_TARGET_DIR="$PWD/$CARGO_TARGET_DIR"
fi
if [[ -n ${JAVA_HOME:-} && $JAVA_HOME != /* ]]; then
    export JAVA_HOME="$PWD/$JAVA_HOME"
fi
cd "$root"
cargo_target=${CARGO_TARGET_DIR:-$root/target}
host_export="$root/canvas-server/build/rustolia/plugin-host"
native=
if [[ $plugin_host == true ]]; then
    case "$(uname -s)" in
        Linux) native=librustolia_jvm.so ;;
        Darwin) native=librustolia_jvm.dylib ;;
        *) die 'Use Linux or macOS to package the JVM host.' ;;
    esac
fi

source scripts/rustolia-snapshots.sh
collect_snapshot() {
    local name=$1 snapshot
    for snapshot in "$root/target/registry/$name" "$cargo_target/registry/$name"; do
        if compatible_snapshot "$snapshot" "$4" "${5:-}"; then
            snapshots+=("$snapshot")
            return
        fi
    done
    missing+=("$name")
    gradle_args+=(-I "parity/$2.gradle")
    gradle_tasks+=(":canvas-server:rustolia${3}Dump")
}
collect_snapshots() {
    snapshots=()
    missing=()
    gradle_args=(--quiet --console=plain --no-configuration-cache --no-parallel -I parity/plugins/trace.gradle)
    gradle_tasks=(:canvas-server:rustoliaPackagePluginHost)
    gameplay_snapshots collect_snapshot
    map_color_snapshot collect_snapshot
    generation_snapshots collect_snapshot
}
collect_snapshots
if [[ -n ${missing[0]:-} && ( $skip_build == true || $plugin_host == false ) ]]; then
    die "Missing or incompatible snapshots: ${missing[*]}. Export them with scripts/start-rustolia.sh --prepare-only first."
fi

build_java_assets() (
    if [[ -n ${JAVA_HOME:-} ]]; then export PATH="$JAVA_HOME/bin:$PATH"; fi
    trap './gradlew --stop --quiet --console=plain </dev/null || true' EXIT
    if [[ ! -f canvas-server/build.gradle.kts || ! -f canvas-api/build.gradle.kts ||
          ! -f paper-api/src/main/java/org/bukkit/Bukkit.java ||
          ! -f paper-server/src/main/java/org/bukkit/craftbukkit/CraftServer.java ||
          ! -f canvas-server/src/minecraft/java/net/minecraft/server/MinecraftServer.java ]]; then
        ./gradlew --quiet --console=plain --no-configuration-cache --no-parallel applyAllPatches </dev/null
    fi
    ./gradlew "${gradle_args[@]}" "-PrustoliaPluginHostOut=$host_export" "${gradle_tasks[@]}" </dev/null
)

if [[ $skip_build == false ]]; then
    cargo_args=(build --locked -p rustolia)
    if [[ $profile == release ]]; then cargo_args+=(--release); fi
    if [[ $plugin_host == true ]]; then cargo_args+=(-p rustolia-jvm); fi
    cargo "${cargo_args[@]}" </dev/null
    if [[ $plugin_host == true ]]; then
        build_java_assets
        collect_snapshots
        if [[ -n ${missing[0]:-} ]]; then
            die "Missing or incompatible snapshots after export: ${missing[*]}."
        fi
    fi
fi

binary="$cargo_target/$profile/rustolia"
[[ -f "$binary" ]] || die "Missing Rustolia binary at $binary."
if [[ $plugin_host == true ]]; then
    [[ -f "$cargo_target/$profile/$native" ]] || die "Missing JVM library in $cargo_target/$profile."
    [[ -f "$host_export/rustolia-plugin-host.jar" && -f "$host_export/agent.txt" && -f "$host_export/classpath.txt" ]] ||
        die "Missing Gradle plugin-host export at $host_export."
    agent=$(cat "$host_export/agent.txt")
    if [[ "$agent" != *.jar || "$agent" == */* || ! -f "$host_export/lib/$agent" ]]; then
        die "Invalid or missing JVM agent named by $host_export/agent.txt."
    fi
fi

mkdir -p -- "$(dirname "$out")"
stage=$(mktemp -d "$(dirname "$out")/.rustolia-package.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
chmod 755 "$stage"
mkdir -p "$stage/data/registry"
install -m 755 "$binary" "$stage/rustolia"
cp "${snapshots[@]}" "$stage/data/registry/"
cat > "$stage/start.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
dir=$(CDPATH= cd -- "$(dirname "$0")" && pwd -P)
cd "$dir"
case ${1:-} in
    --no-plugins|--plugins) set -- server "$@" ;;
esac
exec "$dir/rustolia" "$@"
EOF
chmod 755 "$stage/start.sh"

if [[ $plugin_host == true ]]; then
    mkdir -p "$stage/plugin-host/lib"
    install -m 755 parity/plugins/launch.sh "$stage/plugin-host/launch.sh"
    cp "$cargo_target/$profile/$native" "$host_export/rustolia-plugin-host.jar" \
        "$host_export/agent.txt" "$host_export/classpath.txt" "$stage/plugin-host/"
    cp "$host_export"/lib/*.jar "$stage/plugin-host/lib/"
fi

if [[ -d "$out" ]]; then rmdir -- "$out"; fi
mv -- "$stage" "$out"
trap - EXIT
printf 'Packaged %s (%s total)\n' "$out" "$(du -sh "$out" | cut -f1)"
printf '  rustolia, start.sh, data/registry/ (%d snapshots)\n' "${#snapshots[@]}"
if [[ $plugin_host == true ]]; then
    printf '  plugin-host/ (launcher, %s, host JAR, agent marker and runtime JARs)\n' "$native"
fi
