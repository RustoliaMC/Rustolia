# Hopper transfers

With the patched sources, JDK 25 and the registry, furnace and brewing
snapshots prepared, run these checks at the project root.

```sh
cargo test --locked --test hopper_parity -- --ignored
cargo test --locked --lib -- hopper --include-ignored
cargo test --locked --test play_parity -- --ignored canvas_hopper_viewers
```

[HopperTrace.java](HopperTrace.java) drives the pinned hopper menu and
block entities with controlled level lookups, a simulated player and a
fixed redstone clock. The [Rust comparison](../../tests/hopper_parity.rs)
checks six quick moves, five pickups and one hotbar swap, including cursor,
client predictions and the player slots. It checks 30 transfers and all
60 before and after hopper records. Twelve ticks only push, seven only pull,
three do both and eight move nothing. These cases include previously ticked
and unticked destination hoppers, sided furnace and brewing access, full
and disabled hoppers and the default eight-tick cooldown. Java transfer
events are disabled for this comparison. Seven transfers use double
chests, including the boundary between slots 26 and 27, the last slot
and a blocked lid. Slot order starts in the right half.

[HopperMoves](HopperMoves.java) and [the event replay](../../src/hopper/event_comparison.rs)
compare 22 transfer ticks and 28 listener calls. They check push and pull
cancellation, retries, skipped callbacks and the difference between
mutating the item returned by the getter and replacing it with setItem.
The [plugin test](../../tests/plugin_launcher.rs) cancels a hopper push,
replaces the retry with a diamond and checks both client and saved slots.

[Owner ticks](../../src/play/world/hoppers.rs) stage the hopper and its
neighbors before publishing their contents. They defer edits to chunks
held by file writers and skip unavailable neighbors. Ground collection
uses the item bounds, keeps partial stacks and pauses across the paired
ground and chunk checkpoint. The [owner test](../../src/play/world/ground/hopper.rs)
exercises failed publication, an item crossing a chunk boundary and a
successful retry. The [circuit test](../../src/play/world/circuit/tests.rs)
checks a redstone lock across a chunk boundary and comparator output.

The [live client](../play/LocalClient.java) shares a five-slot menu with
another player. Of 11 stone, six settle from the cursor on disconnect.
After restart, the other five move into a newly placed chest.
The [ground pickup listener](../plugins/host/SignalClient.java) exercises
a separate event. A plugin vetoes the first pickup of three emeralds
and accepts the same entity on retry. Both the callback order and saved
hopper contents are checked. Changing the offered stack in that callback
prevents collection in this prototype.

The current implementation handles ordinary native hoppers, other hoppers,
single and double chests, barrels and supported machines. It uses default
transfer settings. A double chest requires both halves on the same available
owner. Rust defers a transfer if the other half is missing or busy. Canvas
can use a single half when the partner is unloaded. Listener edits are
limited to plain one-item replacements. Count and metadata edits, arbitrary
inventory mutation, copied hoppers, deferred loot, minecarts, recovery
across separate saves and exact cross-chunk tick order remain open.
