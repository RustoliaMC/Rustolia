# Loom menu comparison

Use JDK 25 and the [vanilla registry snapshot](../registry/README.md)
from the same patched Canvas checkout.

```sh
cargo test --locked --test loom_parity -- --ignored
```

The test runs the compiled Canvas `LoomMenu` and replays 14 scenarios in
Rust. It compares opening packets and 194 snapshots of ordered pattern
choices, selected indices, slot contents and cursor stacks. The actions
cover all 32 ordinary choices and ten pattern items, invalid buttons,
an unrelated item, pickups and shift-clicks. Taking a result consumes
one banner and one dye while leaving the template in place.

At six existing layers, a slot change clears the preview. The pinned
Java menu still accepts an explicit pattern button and produces a
seventh layer. The fixture checks both transitions with and without a
template, including the reset after taking that result.

The test supplies a mock player and level. It runs without plugin
listeners and bypasses the prepare-result hook. It checks encoded menu
snapshots directly. Sound timing, packet delivery and plugin overrides
are outside this comparison.
