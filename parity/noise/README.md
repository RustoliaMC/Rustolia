# Gradient and octave noise

From the repository root, use the pinned Canvas sources with JDK 25.

```sh
cargo test --locked --test noise
./gradlew applyAllPatches
cargo test --locked --test noise_parity -- --ignored
```

The fixture samples the patched `PerlinNoise`, `SimplexNoise` and
`NormalNoise` implementations. This version uses `GradientNoise` for
the permutation table and random offsets. The older `ImprovedNoise` name
is absent from the pinned sources.

Each run compares 2D and 3D samples, accumulated Perlin derivatives,
offset and offset-free Simplex noise, octave normalization, sparse stacks,
legacy Nether initialization and scaled grid accumulation in Java buffer
order. Six seed values exercise three random stream types. The test checks
19,692 raw float fields and 18 subsequent random words without a tolerance.

The Rust volume path uses scalar sampling per layer. It preserves the layer
order and scaling of Canvas, without the patched column cache. The fixtures
use the default coordinate wrapping rules. Debug Far Lands mode, density
function graphs, biome routing and complete chunk generation are separate
parts of the port.
