# Bucket targeting

Use the vanilla registry export first, then generate the local block targeting snapshot.

```sh
./gradlew --quiet --no-configuration-cache -I parity/targeting/trace.gradle :canvas-server:rustoliaTargetDump
cargo test --locked --test targeting_parity -- --ignored
cargo test --locked --test play_parity canvas_buckets -- --ignored
```

The exporter deduplicates ordered outline, interaction and isolated source fluid boxes. It records the Java water and lava replacement rules, container flags and plant offsets. Rust checks the version, CRC, block order, indices and finite bounds before using the snapshot.

The Java test uses the patched BlockGetter and Entity view vectors. It compares 8,192 rays over a seeded grid with half slabs, fences, wet blocks, plants, water and lava. It checks misses, faces, positions, inside hits and locations. A second test sends use packets with both hands to the Rust server. It places and picks up water and lava, drains a waterlogged slab with a stack of buckets, checks a miss and inspects the saved inventory.

These are empty-context outlines. Dynamic shapes, stacked-fluid shape cache behavior, specialized containers, block entities, target destruction when a drained block loses support, evaporation, sounds and statistics still need coverage. The independent flow simulation requires the [fluid export](../fluids/).

The same 8,192 segments also run with `COLLIDER` and `NONE`. Rust compares
the clear or obstructed result against the Java clip using the registry's
empty-context collision boxes. This path supports the optional [item merge
wall check](../drops/) without requiring the outline snapshot.
