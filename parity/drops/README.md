# Item entities

Use JDK 25, patched Canvas sources and a generated [registry](../registry/README.md).

```sh
cargo test --locked --test drops --test drops_parity -- --ignored
```

The Java oracle runs ItemEntity.tick for 100 ticks against a floor and a wall.
The fixture supplies a mocked level and movement boundary, resolves movement
with Moonrise and runs Entity's collision restitution. It checks 4,096 stack
size pairs with the game merge helpers, inventory pickup capacity, actual
player throw motion, item NBT in both directions, and six clientbound codecs.

The Rust component expects the region owner to publish snapshots and perform
cross-region handoffs. Block collision uses the registry's static shapes.
The live owner applies buoyancy and [fluid currents](../fluids/). These
Java trajectories cover dry motion. Dynamic shape contexts, damage
sources and plugin callbacks remain outside this comparison.

## Collection and merging

The [Java comparison](../../tests/drops_parity.rs) checks 108 pickup
boundaries for items and experience orbs. It uses the standing, crouching
and swimming dimensions from Avatar and the nearest double on each side
of all six faces. The [owner test](../../src/play/world/tests.rs) covers
a hovering stack across a chunk edge, a stale view, competing collectors
and a second region. A [socket test](../../tests/play_parity.rs) verifies
that a player who travels away sees the same entity ID on return and
receives the stack exactly once through a restart.

With a configuration directory the local play command reads
`world-settings.default` and `world-settings.minecraft:overworld`
from `spigot.yml`. This covers `merge-radius.item` and `item-despawn-rate`.
For config version 12 and below a matching legacy world section takes
precedence in memory. The fixture compares eight combinations against
SpigotWorldConfig. The native test also checks that no file is rewritten.

The server applies `entities.behavior.only-merge-items-horizontally` and
`fixes.fix-items-merging-through-walls` from `config/paper-world-defaults.yml`
and then the disposable dimension's `paper-world.yml`. The wall check uses
the [static collision ray](../targeting/). A missing cell blocks a merge.
Negative radii and malformed Paper flags produce an error. Per-material
despawn times and contextual collision shapes are still pending.

## Owner transfers and competing pickups

Use the registry snapshot and the same Java setup as above. These tests run
the Rust world executor in temporary directories without a network listener.

```sh
cargo test --locked --lib play::world::ground -- --include-ignored
cargo test --locked --lib pickup_follows_the_owner -- --ignored
```

[The owner tests](../../src/play/world/ground/owners.rs) park two actual
region owners, enqueue a drop on each, then join them with a temporary
bridge of loaded sections. While the merged owner is busy, four requests
queue against the original stacks. Removing the bridge splits the owners.
Two players take 2 and 3 diamonds from a stack of 13 in queue order.
A second owner awards its 7 diamonds once. The stale attempt for those
diamonds fires no event. After a save and reopen the first stack has the
same UUID and 8 diamonds. Collecting them, saving and reopening again
leaves no items.

The [Java trace](DropsTrace.java) calls Moonrise `EntityLookup.getEntities`
against real `ChunkEntitySlices` populated with mocked item bounds. Both
the Java trace and Rust owner tests read [seven simultaneous pickups](pickup-order.tsv).
The rows give expected visit order as entity ID, X, Y and Z. Items enter
the slices in ID order. Traversal goes by region Z then X, chunk Z then X,
and vertical section. Items within each section follow arrival order.
A move within the same section leaves the item in place. Crossing a chunk
or vertical section appends it at the destination. Removing an item
preserves the relative order of survivors.

The trace also calls `ItemEntity.playerTouch` with a real `Inventory` and
mocked player, item and level collaborators. A survival inventory with room
for two takes two of thirteen diamonds without a take animation. A full
inventory leaves the eleven in place with a pickup delay of -1. Once
space opens, the final pickup animates eleven. Creative mode consumes the
overflow after a partial insertion and animates thirteen. Both normal and
event-driven Rust pickups cover these results.

The [claim guard](../../src/play/world/ground/claim.rs) checks attachment
on the owner and again when publishing a result. A queued transfer,
detachment for respawn or retirement blocks that exchange. No scheduler
or item index lock crosses a listener callback. A request timeout closes
the pending exchange or recovers an already committed result. This covers
the local handoff to the connection worker. Separate player and ground
save files still have independent commit points after a process crash.


## Movement, removal and reloading

`DropsTrace.movingPickups` calls the patched `EntityLookup.moveEntity`,
`ChunkEntitySlices.removeEntity` and `getEntities` on six mocked item
entities. The [eleven observations](moving.tsv) give the operation,
live pickup order and the destination chunk's `getAllEntities` order.
The Java parity test regenerates the rows and compares them to this
file. [Rust owner tests](../../src/play/world/ground/owners/movement.rs)
use those same rows to check both lists at each step.

The chunk uses a separate array when saving. Removing an entry puts the
last element into the vacant slot. In the trace, removing item 4 changes
the live list to `3,5,6,1,2` and the chunk array to `1,3,2,5,6`. After
another removal and four section crossings the live list is `6,2,5,1`. Rebuilding
the slices from the array yields `5,6,2,1`. The Java harness re-adds
entities in that array order. The Rust test performs a file save and
reopen and checks the resulting inventory and take events with and
without a pickup listener. A region split or temporary loss of watchers
keeps resident ground entities and their live arrival order intact.

The [Rust index](../../src/play/world/ground/slices.rs) covers active
items and XP orbs. It uses the Overworld section bounds and adds no
private NBT fields. Copied saves retain the relative order and NBT of
unmanaged roots. Tests cover an XP removal that moves an item in the
saved list, and two item merges that discard entities out of ID order.
The Java movement fixture isolates one move at a time. Ordering between
simultaneous moves in the Rust owner batch follows its entity-ID tick
order. Interleaving with unmodeled mobs, passengers or plugin-driven
changes remains outside this comparison.
