# Redstone signals and scheduled block ticks

The [Rust evaluator](../../src/redstone.rs) reads registry block states,
conductor flags and support masks. The [neighbor stack](../../src/redstone/chain.rs)
visits west, east, down, up, north and south. A group yields to newly
queued groups before its next face. Each top-level notification starts
a new `max-chained-neighbor-updates` count. The default wire evaluator
orders the seven neighboring groups by the Java block-position hash,
including collisions and negative coordinates.

The [owner](../../src/play/world/circuit.rs) checks support, handles
main-hand controls and propagates block edits and fluid changes. A private
overlay retains intermediate wire changes. A synchronous listener sees
the old state and any earlier writes in the same chunk. Subscribers get
the final state at each changed position in first-write order. A busy
destination can defer a switch pulse. Unavailable inputs are unknown.
The owner checks the seam when a tracked chunk gains a missing neighbor.
Opening a complete view preserves a previously vetoed lamp shutoff.

A listener must return the exact proposed current to allow a binary
change. Wire listeners can substitute a current from 0 through 15. For
example, a listener limiting a single wire to six can receive eight
callbacks for one lever click as updates return to the wire. The server
sends a rejected control's old state to the player. A lever click goes
to all players in range. The button press excludes the initiating player.
Nearby players hear button release and copper bulb changes.

Stone and polished blackstone buttons request release after 20 ticks.
The remaining buttons request 30. A second press cannot extend the delay.
A lamp lights immediately and rechecks power four ticks after losing it.
A bulb flips its lit bit only on a rising edge. A floor or wall torch
samples its support after two ticks. Eight successful extinguishes of the
same torch within 60 ticks cause event 1502 and a 160-tick recovery delay.

[Observer placement](../../src/redstone/placement.rs) selects the nearest
direction the player faces, including up and down. A shape update on the
watched face schedules a pulse after two ticks. The opposite face powers
for two ticks. Repeated updates during the wait or pulse do not extend it.
Barrel lids, furnace lighting, brewing bottle states and chest reshaping
can trigger a pulse. Slot edits alone do not.

Both edges send shape updates. On the rising edge, the owner schedules
downstream observers before scheduling the falling edge. A listener
vetoing the falling edge leaves the observer powered with no retry.
With `redstone.disable-signals`, observer chains still pulse but lamps
receive no power. Removing a powered observer with a pending tick
notifies its output. A powered replacement keeps that tick if it is
still pending, otherwise its powered flag clears on placement.

[Trapdoors](../../src/redstone/trapdoor.rs) track hinge position and power
separately. Manual use leaves the power flag unchanged. Iron trapdoors
require a signal. Supported signal edges check the redstone listener,
queue water ticks on wet trapdoors and update dust above an opening hatch.
Wind charges, explosions, copper aging and vibration events remain open.

A repeater faces its input. A permitted main-hand click cycles its delay
through two, four, six and eight ticks. An already powered input requests a
one-tick update on item placement. A shorter pulse still turns the repeater
on for its set delay. Power from a side repeater or comparator locks it.
The queue saves the requested tick priority as well as the delay.

A [comparator](../../src/redstone/comparator.rs) resamples the rear and
side inputs after two ticks, or after one tick on powered item placement.
A permitted click switches between compare and subtract and refreshes
the output immediately. The [block entity](../../src/chunk/block_entity.rs)
stores `OutputSignal` separately from the powered bit. A binary event veto
keeps the new output and mode but prevents the powered bit change and
front notifications. A change from one positive output to another can
update a wire or schedule a downstream comparator without a binary event.

Comparators read supported analog sources directly or through one conductor.
[Container readings](../../src/play/world/circuit/analog.rs) use the
configured barrel capacity, both chest halves, the chest obstruction
setting and the slots in furnaces, smokers, blast furnaces and brewing
stands. The owner publishes both halves of a chest before checking
comparators. It queues the resulting block ticks before acknowledging
the inventory write, even while simulation is paused. Slot changes from
cooking and brewing reach the queue in the same owner tick.

The [tick queue](../../src/play/world/circuit/ticks.rs) keeps remaining
delays in the chunk's Anvil `block_ticks` list. Saved delays start at
the chunk's first promotion to block ticking. A new request starts
immediately, even in a loaded chunk that has never ticked. Once started,
delays keep counting down while the chunk is suspended. Overdue requests
can have negative saved delays. Dispatch waits for ticking to resume.
Other scheduled blocks and unknown fields remain in the list. Recent
torch toggles expire on the region clock even with no pending tick.
A scheduled torch restart persists on disk.

Redstone, [scheduled fire](../farming/#fire-placement-and-spread) and [leaf distance updates](../../src/play/world/farming/leaf_ticks.rs)
share a limit of 65,536 scheduled blocks per region tick. Each chunk
orders ticks by deadline, priority and insertion order. The owner
compares only the first due tick of each chunk, using priority and
insertion order. Deferred requests retain their deadline, priority and
insertion order. A repeat request for the same block type and position
leaves the pending tick unchanged.

The owner collects the due blocks once. It publishes consecutive fire
and leaf changes before invoking the next redstone listener. The
[mixed callback check](../../src/play/world/tests/mixed_ticks.rs) puts
a fire, two leaves and a powered button on one deadline. At release the
listener sees the fire extinguished and only the first leaf updated.
The viewer then receives all four changes in order. The
[leaf queue check](../../src/play/world/farming/leaf_ticks.rs) interleaves
requests from two source chunks, with and without a write in progress.

In a second mixed deadline, two powered observers face changing leaves.
The first ignores a leaf change just before its falling edge. The second
receives its update just after powering off and starts another pulse.
The saved tick list contains two leaf rechecks followed by one observer
request due two ticks later.

[Fluid callbacks](../fluids/#scheduled-fluid-order) follow the block
pass with a separate limit of 65,536. The owner advances the fluid clock
first so new requests keep their full delay. The
[waterlogged trapdoor check](../../src/play/world/liquid.rs) reopens the
saved tick lists after a button release. Both new requests have five
ticks left while an older one has four.

Anvil saves insertion order within each chunk. Unpacking assigns negative
`subTickOrder` values starting at the negated list length. Two chunks can
then tie exactly. The [region index](../../src/play/world/level_ticks.rs)
uses the iteration order of Canvas's fastutil map and the tie rules of
Java's priority queue. While draining one chunk it keeps that chunk on
an exact tie. New requests use a world-wide counter shared with fluids.

The [holder](../../src/holder/readiness.rs) records the order of its first
promotion from `Full` to `BlockTicking`. This tells both queues when to
unpack saved entries, even if the holder drops out of ticking range
before the owner runs. Returning to that range keeps the original order.
[Detaching the generated chunk](../../src/holder/unload.rs) clears the
record, even if another ticket arrives before the save finishes. A fresh
request can register an otherwise inactive queue before it unpacks.

The [owner regression](../../src/play/world/level_ticks.rs) holds a writer
across one promotion and detaches another chunk's last view. Both block
and fluid queues register during the write, with dispatch and saved delays
held until release. An unwatched chunk with live requests keeps its clocks
while its generated data remains resident. It is hidden from ordinary
block queries and cannot dispatch. Reattaching preserves the original
registration order and overdue delays. The test also checks that the
dormant queues leave with the generated chunk.

## Java comparisons

The [component trace](RedstoneTrace.java) invokes the assembled Canvas
block methods on a small grid with a region-local feedback flag. It
allows the proposed current. The [Rust comparison](../../src/redstone/tests.rs)
checks 14,960 records.

| Inputs | Checks |
| --- | --- |
| 384 seeded 25-cell neighborhoods | Wire shape, support, target strength, direct and neighboring signals, including 55 cases with signals disabled |
| 384 lever and button states | All mountings and initial powers, direct output on six faces, click state, scheduled delay and release without arrows |
| 272 lamp and copper bulb transitions | Power suppression, edge behavior, delayed shutoff and repowering |
| 96 changes across 16 circuits | Full sweeps of Java's default wire evaluator check settled power and the receiver response to that power on lines, loops, steps and two-source layouts |
| 9,216 adjacent-air placements | A lever and a stone button, 12 views, six clicked faces and all 64 stone support masks, including alternate supports and failed placement |
| 4,608 adjacent-air torch placements | The same angles, faces and masks, with a fence for floor support, solid walls, an unobstructed build and no listener changes |

The [ordered trace](ChainTrace.java) drives the actual collecting neighbor
updater and default wire evaluator. Its 204 actions include those 96 edits
again, this time with the intermediate transitions. It compares 2,655 current
proposals and decisions, 2,676 writes, 41 distinct scheduled requests and
124 sounds. The fixture supplies loaded cells, owner checks, synthetic
listener results and the neighbor flag of each write. It bypasses the
physics event and calls the relevant neighbor method. Limits of 0, 1, 6
and 15 intentionally trigger the Java limit diagnostic. An unlimited
scenario and the usual one-million limit also run.

The [torch fixture](TorchTrace.java) compares 820 observations using
actual block methods with a controlled region clock, mocked world and
event decisions. It checks all five mountings, a pending tick, blocked
recovery, event vetoes, 15 burnout effects and the 60/61-tick boundary.

The [observer trace](ObserverTrace.java) and [Rust owner replay](../../src/play/world/circuit/tests/observer.rs)
matched on 637 placement angles and 49 circuits run with signals enabled
and disabled. The 2,446 steps compare block states, pending tick delays
and insertion order across four loaded chunks, and 492 ordered current
proposals with 36 vetoes. Cases cover all six watched faces, ignored
faces, repeated updates, lamps powered directly or through stone, three
observers in series, opposing observers, a six-way branch and replacement
before and after a pending tick falls due. Java uses the Canvas collecting
neighbor updater and `LevelTicks` on a sparse level. The fixture supplies
listener decisions and bypasses `BlockPhysicsEvent`.

The [block tick trace](TickOrder.java) runs Canvas `LevelTicks` and
`LevelChunkTicks` on two 25-chunk grids. The [owner replay](../../src/play/world/circuit/tests/order.rs)
matched the block types and order of 462 dispatches and every remaining
delay and priority across 148 frames. The 514 requests include 52 duplicates
while work is pending or deferred. Cases cover repeaters, comparators,
observers, lamps, fire and leaves. Budgets range from zero to 65,536.
Reloading produces exact ties after hash table growth and wraparound.
Each grid splits and merges with clock offsets of +337 and −71 ticks.
In the final tie two saved queues share one hash bucket. The second
coordinate activates first, suspends, then returns after the other
activates. Both suspend before the next frame. Their deadlines age
and the first activation still determines the order of registration.

[MixedTicks.java](MixedTicks.java) runs actual leaf and observer ticks
and the collecting neighbor updater in one sparse chunk. Four cases
swap each leaf with its observer at a shared deadline and priority.
The [owner comparison](../../src/play/world/tests/mixed_ticks.rs) matched
16 ordered writes, eight falling edges including the watched leaf state
at each callback, and 12 packed requests. Eight requests recheck leaves
after one tick. Four retrigger observers after two ticks, only when the
leaf changed after the falling edge. Java allows the proposed current
and bypasses the physics event.

With JDK 25, assembled Canvas and `target/registry/vanilla.bin`, run the
following from the repository root to regenerate and replay these traces.

```sh
cargo test --locked --lib observer_placement_chains_pulses_and_vetoes_match_canvas -- --ignored
cargo test --locked --lib cross_chunk_tick_order_cap_and_repack_match_canvas -- --ignored
cargo test --locked --lib mixed_leaf_observer_deadlines_match_canvas -- --ignored
```

The [repeater trace](RepeaterTrace.java) checks 6,489 records. The cases
cover 64 states, 128 clicks, 128 placements, 3,072 neighbor changes, 3,072
ticks, 16 short pulses and nine support blocks. Java uses a sparse level
and records schedule requests. The test supplies the build permission,
pending-tick flag and listener decisions. A separate Rust owner test checks
the saved delay and priority, side locking, short pulse and support removal.

The [comparator trace](ComparatorTrace.java) feeds 4,864 records to the
[Rust comparison](../../src/redstone/comparator/tests.rs). The sparse
level runs 256 placements, 2,048 neighbor checks followed by forced
ticks, and 2,048 use attempts. It saves and restores the Java comparator
entity after each action. The cases include all output levels, signal
suppression, both priorities, 1,597 binary proposals with 454 vetoes
and 1,536 mode clicks. The fixture supplies build permission, pending
ticks and event decisions, and stops at the output notifications.
Another 512 records run the Java container signal calculation on eight
inventory sizes with stack limits of 1, 16 and 64. Rust owner tests
exercise a two-comparator chain across restart, vetoes, support removal,
side locking and a cross-chunk double chest behind stone.

A [disconnect regression](../../src/play/world/circuit/tests.rs) pauses
simulation, commits a chest inventory and releases the last view before
another simulation tick. It checks a comparator across a chunk boundary
from a single chest, then a double chest with only the distant half full.
After a checkpoint and restart, each case retains the two-tick delay.
The first tick leaves the output at zero. The second sets it to 15 for
the single chest and 8 for the double chest.

The [JVM comparison](../plugins/host/SignalReference.java) uses a real
listener, event factory and plugin manager. The reference uses a fixed
grid and invokes the delayed tick after verifying its requested delay.
A [protocol peer](../plugins/host/SignalClient.java) tests the same listener
on the Rust owner. The comparison checks all 14 event rows, same-chunk
reads, ownership, packet states, sounds and saved blocks.

[Owner tests](../../src/play/world/circuit/tests.rs) exercise stalled writes,
stale clicks, suspension, restart, support loss, vetoes, unseen inputs and
burnout. [Play comparisons](../play/#redstone) check states, sounds,
timing and restart, including a repeater and a comparator reading
changing cauldron levels. Run `scripts/check-rustolia.sh --java` with
JDK 25. After building the registry, repeat the focused checks with

```sh
cargo test --locked --lib -- --include-ignored redstone:: circuit::tests comparator_output_preserves
cargo test --locked --lib -- --include-ignored first_activation_with_writer_and_dormant_view_clocks block_tick_activation_tracks_promotions_across_reentry
cargo test --locked --test play_parity -- --ignored canvas_redstone_crosses_chunks canvas_disabled_signals canvas_floor_and_wall_torches canvas_repeater_crosses_chunks canvas_comparator_transmits_cauldron_levels
cargo test --locked --test plugin_launcher -- --ignored redstone_listener_matches_canvas
```

The [trapdoor trace](TrapdoorTrace.java) calls the pinned trapdoor and
signal methods with a mocked world. The [Rust comparison](../../src/redstone/trapdoor_comparison.rs)
matched 576 placements and 672 transitions across oak, cherry, bamboo,
crimson, iron and exposed copper. It checks manual use, power changes,
listener vetoes, disabled signals, collision bounds, water scheduling
and sound recipients. Explosion toggles and dust removal remain outside
this fixture.

```sh
cargo test --locked --lib redstone::trapdoor_comparison::trapdoors_match_canvas -- --ignored --exact
```

## Doors, gates, fences, panes and bars

[Door placement](../../src/redstone/door.rs) needs a sturdy floor and
two replaceable cells. The [hinge calculation](../../src/redstone/placement.rs)
uses facing, full collision blocks on both sides at both heights, adjacent
lower doors and the hit position. Power at either half opens the pair on
placement. A main-hand click on either half toggles wooden and copper doors
without changing the recorded power. Iron doors require a signal.
The [owner](../../src/play/world/circuit/doors.rs) checks both halves and
publishes the pair together. Harvesting the top uses the lower half's loot.

Opening a [gate](../../src/redstone/gate.rs) while facing opposite its
stored direction reverses it. Closing keeps the new facing. A wall on
either side across the gate sets `in_wall`. For doors and gates, a power
edge sets both `open` and `powered` if the listener accepts it. A change
to `powered` alone is silent.

[Fences, panes and bars](../../src/redstone/fence.rs) check each horizontal
face separately. Wooden and nether brick fences form separate groups.
Both join gates along the gate's width, even when open. Panes and bars
join each other and walls. Placement in source water sets `waterlogged`.
Any of the six neighbor faces can request a five-tick water update on a
wet block, including a vertical update that leaves every arm unchanged.

The Java fixtures run the pinned block methods on sparse mocked levels.
The door fixture delivers the counterpart's vertical shape update directly.
Door and gate cases compare collision bounds and the order of current
proposals, block writes and sounds, including exclusion of the clicking
player. They supply listener decisions, including a replacement current
of seven, and exercise disabled signals.

| Java fixture and Rust replay | Matched cases |
| --- | --- |
| [Doors](DoorTrace.java) · [replay](../../src/redstone/door_comparison.rs) | 22 variants, 3,420 placements, 660 shape updates and 2,464 hand or signal actions. Oak cases include blocked space, slabs, adjacent doors and the upper build limit. |
| [Gates](GateTrace.java) · [replay](../../src/redstone/gate_comparison.rs) | 13 variants, 936 placements, 576 oak wall checks, 1,664 hand toggles and 2,080 signal checks. |
| [Connections](FenceTrace.java) · [replay](../../src/redstone/fence_comparison.rs) | 428,676 horizontal checks against every registered neighbor state for dry oak fence, nether brick fence and iron bars. Across all 40 variants, 3,840 placements and 15,360 shape updates include 7,680 water requests. |

The [owner test](../../src/play/world/circuit/tests.rs) checks a blocked
upper cell, a pending writer, paired revisions and one drop after loss of
support. The [Java client](../play/LocalClient.java) visits twice per
scenario, with a server restart between visits. In survival it places
adjacent oak doors with opposite hinges, clicks the upper halves of oak
and iron doors and checks iron door power. Mining the oak door's top
costs one axe use and drops one door. The second scenario checks gate
reversal, power sounds, saved connections on both sides of the gate and
between glass and iron bars, then removal of those connections.

These checks cover item placement on editable worlds. They leave copied
worlds, arbitrary door states supplied by commands, explosions, copper
weathering and full physics event dispatch outside the comparison. The
wet cases stop at the water tick request and its delay.
With JDK 25, assembled Canvas and the vanilla registry and loot snapshots,
run the focused checks from the repository root.

```sh
cargo test --locked --lib --test play_parity -- --ignored door
cargo test --locked --lib --test play_parity -- --ignored redstone::fence redstone::gate door_owner_rechecks canvas_door_halves canvas_fence_gate
```

## Remaining gaps

This subset uses default redstone on flat and generated preview worlds.
The world setting `redstone.disable-signals` suppresses signal lookup
while leaving switches interactive. Copied worlds do not run this
simulation. Open cases include complete shape and physics callbacks,
arbitrary listener edits, clicked-block replacement, arrows on buttons,
item frames, cats on chests, additional analog sources such as lecterns
and hoppers, moving blocks and alternate wire implementations. The
container comparison uses generic Java slots. Exact update timing across
live inventory changes and unloads requires further comparison.
Rust declines out-of-range wire currents. The timing checks use chunk
clocks for recent torch history. Long unloads, cross-owner interactions
and arbitrary concurrent edit order still need comparison.

The queue trace supplies holder transitions and checks dispatch independently
of block callbacks. The live server uses the default cap. Exact timing of
concurrent writes, view changes and requests arriving between promotion
and the owner pass still needs direct Java comparison.
The mixed Java comparison covers a single deadline in one chunk. The
fire and button combination, chains spanning unloads and competing writes
still need direct Java comparisons.

## Target blocks

[Target checks](../../src/play/world/circuit/tests/target.rs) measure
the larger offset from the center on the struck face. A projectile can
trigger a pulse across a chunk boundary. A pending deadline prevents a
second pulse. Owner tests exercise a cancelled hit, zero signal, a
disabled clock, restart and a vetoed release.
