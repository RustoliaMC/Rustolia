# Double chest placement, storage and menus

Place two ordinary chests side by side facing the same way. A menu opened
from either side uses slots 0–26 for the right half and 27–53 for the
left. Placing with secondary use held only connects a chest to a suitable
neighbor behind the clicked face. A solid conductor over either half
blocks the menu unless the [world override](../barrels/) is enabled.

Run the checks with JDK 25, the assembled Java sources and the current
[registry snapshot](../registry/).

```sh
cargo test --locked --test double_chest_parity -- --ignored
cargo test --locked --lib paired_chests -- --ignored
cargo test --locked --test play_parity canvas_double_chest -- --ignored
```

[ChestPairTrace](ChestPairTrace.java) invokes the compiled Java block and
container implementations with a test level. It covers 2,304 placements
over four headings, six clicked faces, both hand-use modes, wet and dry
blocks, and 24 neighbor arrangements. For each of the 272 resulting pairs
it compares both menu entry points and the neighbor state after pairing
and separation.

The [owner test](../../src/play/world/tests.rs) includes a pair in one
chunk, a pair across chunk edges and a pair across the region-file
boundary at X=0. It exercises a stale viewer, writes changing both halves,
reopens the files and removes one half. Each click validates both current
inventories before updating either. Separate chunks use a grouped Anvil
write under ordered region file locks. The [client test](../../tests/play_parity.rs)
checks slot order through a restart, obstruction over the other half,
two block updates from one placement, and the contents left behind after
breaking the empty half.

Ordinary chests with unsupported items, unresolved loot or locks remain
protected. A broken pair with an unavailable partner refuses the combined
menu. Java can fall back to the available half in some cases. Trapped
chests, cats blocking a lid, hopper transfers and cross-file transactions
with a player profile remain open.
