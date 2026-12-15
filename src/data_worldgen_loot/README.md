# Canvas 26.3 data generators

`vanilla()` produces the worldgen, loot, and non-recipe advancement registries.
`trade_rebalance(&base)` produces the loot overrides for the Trade Rebalance
datapack. Use `Registries::datapack_files()` for the relative paths and JSON
values. The subsystem can be mounted as a Rust module or used as a standalone
library with the workspace's `serde`, `serde_json`, and `md5` dependencies.

The built-in generators consume checked-in registry definitions encoded by the
Canvas Java codecs. Each JSONL row contains the registry entry ID, its Java
provider classes, and the codec value. `source_definitions()` selects entries
contributed by a Java provider. `worldgen::dependencies()` exposes the element
and tag holders requested by each Canvas worldgen bootstrap. The standalone
bootstrap resolves the worldgen holders it provides and preserves references to
external registries and tags for consumers of the datapack.

`terrain` constructs and samples the recursive cubic splines directly in Rust.
The Rust loot, advancement, biome, pool, and placement builders can generate
custom entries and return errors for invalid inputs, duplicate registrations,
and unresolved references. Block and entity loot providers can check coverage
against the caller's enabled block tables and entity types.

## Reproducing the reference data

Use an assembled Canvas checkout at revision `0cb80d2c`. Its
`version.json` identifies Minecraft 26.3 and protocol 777. The Java classpath
must contain compiled Canvas server and API classes, their resources, and
runtime dependencies. Use absolute classpath entries in `CANVAS_CLASSPATH` and
set `CANVAS_DATA_SOURCES` to the assembled `net/minecraft/data` source directory.
The Java commands run in a temporary working directory for Canvas logs and
configuration.

```sh
oracle="$PWD/src/data_worldgen_loot/verification/WorldgenOracle.java"
canvas_run="$(mktemp -d)"
(
  cd "$canvas_run"
  java -cp "$CANVAS_CLASSPATH" net.minecraft.data.Main --server --output "$canvas_run/pack"
  java -cp "$CANVAS_CLASSPATH" "$oracle" > "$canvas_run/trace.log"
)
python3 src/data_worldgen_loot/verification/export.py \
  --trace "$canvas_run/trace.log" --canvas-output "$canvas_run/pack" \
  --java-data "$CANVAS_DATA_SOURCES" --inventory parity/inventory/implementation.tsv
```

The Java trace supplies registration ownership, the 153 required vanilla loot
keys, the default biome feature groups, bootstrap dependencies, and six spline
fingerprints. The Java oracle also checks forward holder binding, missing
required loot tables, and duplicate advancement IDs. The exporter checks that each traced registry entry has a
corresponding Canvas-generated file and that each in-scope file has a
registration. The source list comes from the 68 inventory rows marked unmapped
before this port, which include Java package annotations.

The unit tests can run by setting this folder's `mod.rs` as the library path in
an isolated Rust 2024 Cargo manifest with the dependencies above. The module's
crate-root registration belongs to the integrating lane.
