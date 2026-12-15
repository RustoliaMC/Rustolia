# Respawn anchors

On native worlds, glowstone in either hand adds one charge up to four.
Survival consumes one block and creative keeps it. When only the offhand
has glowstone and the anchor has room, the main hand can pass through to
normal item use. The [block owner](../../src/play/world/anchor.rs)
rechecks the player, reach, protection and expected state before committing.
Viewers receive the charge sound and a block update that requests relighting.

[AnchorTrace.java](AnchorTrace.java) compares 180 combinations of charge,
hand, held items and creative status against the pinned block methods.
It checks the action, resulting charge, item count and Java sound call.
The level is mocked. The trace distinguishes activation from charging
without executing a dimension-specific effect.

The owner test rejects stale and busy writes, observes four successive
updates from a second view and reopens the saved block. The
[comparator test](../../src/play/world/circuit/tests.rs) checks strengths
0, 3, 7, 11 and 15 directly and through stone. In the
[live launcher](../plugins/host/SignalClient.java), GardenGuard cancels
the first `PlayerInteractEvent` and permits the second. It checks the
unmodified anchor, clicked face and held amount before both decisions.
The client checks the held-stack correction, sound and debit. The save
contains one charge and one remaining glowstone.

## Scope

[Water checks](../../src/play/world/anchor/water.rs) recognize water above
the anchor or qualifying horizontal flows. Activating a charged anchor in
this case removes it and leaves surrounding blocks intact. The owner
requires a loaded, editable three by three chunk area and checks the
expected charge before committing. The [seam case](../../src/play/world/mobs/wind/owner.rs)
covers exposed and shielded targets. [Ground entity checks](../../src/play/world/ground/wind.rs)
cover item and orb damage, independent immunity switches and impulse.

Copied worlds, dry explosions, Nether spawn assignment and charge use on
respawn remain outside this implementation.

With a current registry export and the assembled JDK 25 server, run

```sh
cargo test --locked --lib -- --include-ignored anchor
cargo test --locked --test plugin_launcher -- --ignored redstone_listener_matches
```
