# Vanilla climate and biome lookup

From the repository root, use JDK 25 and apply the pinned patches.
The snapshot command writes `target/registry/climate.bin` atomically. Keep
that generated data local. Rust resolves biome names using the corresponding
[vanilla registry snapshot](../registry/README.md).

```sh
./gradlew applyAllPatches
./gradlew --quiet --no-configuration-cache -I parity/climate/dump.gradle :canvas-server:rustoliaClimateDump
cargo test --locked --test climate
cargo test --locked --test climate_parity -- --ignored
```

The JVM exports the 7,594 overworld and five Nether entries in Java's
original order, plus the normal and amplified terrain offset spline trees.
The reader checks the checksum, format and game versions, registry references,
interval ordering, spline sizes, recursion depth and finite coefficients.

`Climate::sampler` creates a seed-specific sampler for the overworld,
amplified, large biomes or Nether. Share the sampler across workers and use
one `sampler.resolver()` per worker. The resolver's `fill_chunk` takes chunk X,
chunk Z, bottom section Y and a mutable slice of 64-element sections. It
returns biome IDs through that slice, in ascending section order and
`(y << 4) | (z << 2) | x` palette order. The actual lookups visit X, Y, Z
as required by the previous-leaf tie breaker. Calls to `biome_quart` use
quarter-resolution positions. `ClimateGrid` also accepts six precomputed
density buffers.

The Java comparison checks 2,210 points with both indexed and brute-force
searches. The two approaches choose different equally close biomes in 673
cases. It then compares all six float channels and biome IDs at 972 seeded
positions using the patched `RandomState` climate sampler, plus 15,360
volume-resolved biome entries across twelve chunks. These checks use an
unblended world and the vanilla noise presets. The [terrain comparison](../terrain/README.md) also checks End erosion and
the coordinate-dependent island biome source. For the End, always use
`sampler.resolver()` to select the biome. The six-dimensional searcher
alone can only classify a quantized outer-island erosion value. It lacks
the chunk coordinates needed to select the main island. Custom datapack
routers and existing-world blending are separate.
