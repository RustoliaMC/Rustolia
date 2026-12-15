# Canvas world generation randomness

Run the Rust and Java comparisons from the project root with JDK 25 and
the matching patched server.

```sh
cargo test --locked --test random
./gradlew applyAllPatches
cargo test --locked --test random_parity -- --ignored
```

The Java fixture exercises legacy and Xoroshiro streams, explicit two-word
seeds, both WorldgenRandom wrappers, bounded sampling, positional factories,
Gaussian caching and chunk, decorator, feature and slime seeds. It compares
integer outputs and raw float and double bits over seven seeds. The patched
Java nextDouble converts the assembled value to float before multiplying.
The Rust implementation preserves that rounding and the signed low word
used by the legacy nextLong.

A Rust checkpoint includes the spare Gaussian value and the worldgen counter.
The two-word Xoroshiro constructor also supports the raw Java generator
state. Only deterministic seeded streams are covered. The tests use the
current platform's logarithm for Gaussian sampling. Other math libraries
may round the final bits differently.
