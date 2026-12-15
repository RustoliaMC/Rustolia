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
