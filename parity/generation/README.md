# Terrain output checks

Run these commands at the repository root with JDK 25 and the patched Canvas sources.

```sh
cargo test --locked --test registry_parity -- --ignored
cargo test --locked --test climate_parity --test terrain_parity -- --ignored
cargo test --locked --test generation_parity -- --ignored
cargo test --locked --test play_parity canvas_reads_seeded -- --ignored
```

The first two commands refresh local snapshots. The generation test exports
the intermediate density pass for chunk (−9, 7) with seed −123456789 in
five presets. [ReadTerrain.java](ReadTerrain.java) opens each Anvil file,
decodes its palettes and compares 425,984 cells, biome quart grids, fluid
update positions and two worldgen heightmaps with Java calculations.
The terrain test separately compares surface and post-carving output.

In 26.3, density, materials and carving run within the same TERRAIN stage.
The exported prototypes keep the conservative BIOMES status and a
`rustolia:terrain` field identifying the last pass. Only a disposable
preview exposes the generated volume as a full chunk in memory for
lighting and network delivery. Saved edits keep the partial status.
These files are test artifacts. Do not install them in an existing save.

The [play fixture](../play/) checks that the Java client can decode all
25 chunks, see the generated surface and rejoin after a saved edit.
Attempting to resume with a different seed must leave the preview intact.
