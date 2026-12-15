# Chorus fruit

Use the registry and consumption snapshots described in [consumption](../consumption/README.md), then run

```
cargo test --locked --test chorus_parity -- --ignored
cargo test --locked --test play_parity canvas_chorus -- --ignored
```

The oracle runs 192 uses through the actual Canvas random teleport operation and downward search. It supplies mocked chunk access, region checks, collision results, liquid queries and the final teleport callback. The Rust resolver checks loaded block states against the synchronized teleport tags, collision boxes and fluid metadata. It matches each resulting position, subsequent random value, sound and particle bytes, and the item cooldown.

The socket test consumes one of two fruits, checks that the player lands over the flat world, acknowledges the move, attempts a second use during the cooldown and checks the saved pose and stack. Dynamic collision shapes and positions beyond the local play bounds are rejected conservatively. Unloaded chunks and destinations outside the player's owner claim cannot be selected. Mounts and cooldown plugin hooks are outside the fixture.
