# Stonecutter and synchronized recipe properties

Use JDK 25 after applying the Canvas patches and exporting the vanilla registry snapshot.

```sh
./gradlew --no-configuration-cache -I parity/stonecutter/trace.gradle :canvas-server:rustoliaStonecutterDump
cargo test --locked --test stonecutter --test stonecutter_parity -- --include-ignored
cargo test --locked --test play_parity canvas_stonecutter -- --ignored
```

The export writes `target/registry/stonecutter.json`. It uses the finalized
recipe manager and checks each result against its client display. The
Rust server encodes the recipe update once when it loads this snapshot.
The packet carries all nine synchronized property sets and 351 ordered
stonecutter options. Clients number those options after filtering by the
input item. The recipe order therefore matters for button clicks.

## Coverage

The fixture compares each property set's membership and the full ordered
stonecutter list. Java's sets have no stable iteration order. Rust writes
them in item registry order.

There are 359 Java menu scenarios covering every option across 81 inputs,
invalid selections and inputs, single and repeated takes, hotbar swaps,
full and partially full destinations and throwing outputs. Each scenario
checks the open packet and five pairs of content and selection packets,
plus button decoding and any dropped stacks.

A Java socket peer receives the recipe update, places a stonecutter in
creative and switches to survival. It locates the desired buttons from
the transmitted displays and verifies an invalid button has no effect.
It cuts nine copper blocks into 72 slabs and three stones into six slabs.
A second connection verifies the saved inventory after restart.

## Limits

The snapshot supports the pinned vanilla recipe format with a single
direct input and a plain stack result. The fixture mocks the world,
player and plugin bridge. Plugin overrides, sound, statistics and
recipe book awards remain outside this check.
