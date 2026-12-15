#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ -n "${JAVA_HOME:-}" ]]; then export PATH="$JAVA_HOME/bin:$PATH"; fi
case "$(uname -s)" in
    Linux) extension=so ;;
    Darwin) extension=dylib ;;
    *) echo 'Run this probe on Linux or macOS.' >&2; exit 1 ;;
esac
case "${1:-}" in
    "") task=rustoliaPluginTrace ;;
    --live)
        : "${RUSTOLIA_PLUGIN_SAVE:?Use cargo test --test live_plugins -- --ignored}"
        mkdir -- "$RUSTOLIA_PLUGIN_SAVE"
        task=rustoliaLivePlugin
        ;;
    *) echo "Unknown probe $1" >&2; exit 1 ;;
esac
cargo build --locked -p rustolia-jvm
native="${CARGO_TARGET_DIR:-target}/debug/librustolia_jvm.$extension"
source scripts/rustolia-snapshots.sh
export RUSTOLIA_PLUGIN_REGISTRY="$PWD/target/registry/vanilla.bin"
if ! compatible_snapshot "$RUSTOLIA_PLUGIN_REGISTRY" "$RUSTOLIA_REGISTRY_FORMAT" RREG; then
    ./gradlew --quiet --console=plain --no-configuration-cache -I parity/registry/dump.gradle \
        :canvas-server:rustoliaRegistryDump
fi
./gradlew --quiet --console=plain --no-configuration-cache -I parity/plugins/trace.gradle \
    ":canvas-server:$task" "-PrustoliaJvm=$native"
