# Nether portal comparisons

[ShapeTrace](ShapeTrace.java) checks frame discovery and completeness,
largest rectangles, relative positions, rotation and collision projection
in both horizontal axes. The [replay](../../src/portal/comparison.rs)
compares coordinates by their floating-point bits. It includes 11 exit
and eight experience orb cases using the pinned level collision search
with supplied shapes. Missing frame data defers the scan.

[PortalTrace](../level/PortalTrace.java) compares 146 player ticks with
four ready transitions, including both default delays and two overrides.
The live contact check samples the current player body. The trace records
a failed travel request. Cooldown and saved state work independently of
destination loading. Swept movement, portal creation and travel still
need implementation.

```sh
cargo test --locked --lib -- --include-ignored portal:: portal_cooldown_ builtin_dimension_metadata
```
