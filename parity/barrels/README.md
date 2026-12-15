# Barrels and chest lids

The default barrel holds 27 slots. In `config/canvas-server.yml`,
set `purpur-containers.barrel-rows` to an integer from 1 through 6.
This setting controls the number of visible rows and the capacity
used when reading a saved barrel. A barrel with an occupied slot above
that limit is protected against edits and removal. Restore the old
row count and empty the high slots before reducing capacity.

A solid block above a barrel leaves it usable. Ordinary chest lids
test redstone conduction and respect
`blocks.chests-can-open-with-full-block-above` in
`config/canvas-worlds.yml`. [Ender Chests](../ender_chest/) always
check conduction. Glass permits a lid to open even though its collision
shape fills the block.

After applying patches and exporting the [registry](../registry/) with
JDK 25, run

```sh
cargo test --locked --test barrel_parity -- --include-ignored
cargo test --locked --lib barrel_open_state -- --ignored
cargo test --locked --test play_parity -- --ignored canvas_barrel canvas_chest
```

The [Java fixture](BarrelTrace.java) loads Rust block entities, checks
the edge slots at every configured size, changes two stacks and saves
them for Rust to reopen. It checks Ender Chest metadata and 1,455
barrel placements including ties between axes. The owner test covers
an overlapping pair of views, the last close, a stale handle after
replacement and a dropped handle. The client tests use a six-row
barrel through a disconnect and restart, then recover 23 diamonds
from the last slot. They also check ordinary chest lids under stone
and glass with both values of the world setting.

The tests exclude container sounds, trapped chests, automated
transfers, loot tables, locks, custom titles and game event listeners.
