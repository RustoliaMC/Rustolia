# Chiseled bookshelves

[ShelfTrace.java](ShelfTrace.java) runs the pinned block, block entity and
hopper code. The [Rust replay](../../src/chunk/bookshelf/comparison.rs)
checks 200 face and edge hits, 17 slot operations and 13 single-tick hopper
cases. It compares the saved contents, occupied flags, last slot and
comparator output. The signal is zero before first use, then the last
slot index plus one, including after removal.

On native worlds the front face selects one of six slots, numbered from
the top left. Either hand can insert one ordinary, writable, written,
enchanted or knowledge book with supported components. Main-hand use on
an occupied slot retrieves it. The [live client](../play/LocalClient.java)
checks ordinary and enchanted sounds, offhand consumption, placement on the
top face, a second viewer after restart and a survival overflow drop.

Hoppers can push and pull. A pull that merges into an existing stack can
leave the old occupied flag and signal even after the book is gone. The
server preserves that Java behavior and checks the actual slot before
handing out a book. Unsupported stacks and copied shelves are excluded
from player and hopper transfers.

## Plugin checks

The [live launcher](../../tests/plugin_launcher.rs) exercises
`PlayerInteractEvent` on the block owner. Denying the block prevents
insertion. Denying only the item still allows the shelf to insert a book
but blocks fallback placement on top. The listener reads a six-slot
snapshot, hit slot and last interaction. Changing the held stack in the
event cancels the interaction. [InteractProbe](../plugins/host/InteractProbe.java)
separately checks the shelf as an `InventoryMoveItemEvent` source.
These views do not support direct inventory writes.

With a current registry export and the assembled JDK 25 server, run

```sh
cargo test --locked --lib --test play_parity -- --include-ignored shelf
cargo test --locked --test plugin_launcher -- --ignored redstone_listener_matches explicit_local_host
```
