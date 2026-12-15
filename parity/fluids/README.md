# Canvas fluid trace

After applying Canvas patches and exporting the vanilla registry, run the
following commands with JDK 25.

```sh
./gradlew --no-configuration-cache -I parity/fluids/trace.gradle :canvas-server:rustoliaFluidDump
cargo test --locked --test fluids --test fluids_parity --test fluids_cauldron -- --include-ignored
cargo test --locked --lib cauldron -- --include-ignored
cargo test --locked --lib cross_chunk_fluid_order_cap_and_repack_match_canvas -- --ignored
cargo test --locked --lib -- --ignored fluid_front_waits_for_ scheduled_button_release_keeps first_activation_with_writer_and_dormant_view_clocks
cargo test --locked --test play_parity -- --ignored canvas_water_flows_ canvas_buckets_place_
cargo test --locked --test play_parity canvas_cauldron_levels -- --ignored
cargo test --locked --test play_parity canvas_patterned_banner_wash -- --ignored
cargo test --locked --test plugin_launcher explicit_local_host_uses_folia_dependencies_and_real_tcp -- --ignored
```

The exporter builds `target/registry/fluids.bin` from the same vanilla data
pack as `RegistryDump`. It records liquid acceptance, solidity, waterlogging
and the collision faces used by Moonrise. The Rust reader verifies the version,
checksum, block and fluid IDs, wet-state transitions and face table.

The differential test runs 180 sparse worlds through the generated Java
`FlowingFluid.tick`, including the Canvas slope search. It checks flow vectors,
ordered block writes, new scheduled ticks and lava interactions. The fixture
supplies an isolated loaded block view, forwards liquid neighbor and shape
updates, and lets Bukkit events proceed without plugin changes. It also checks
all six water-to-block faces of every state and the Java `SavedTick` codec
with overdue ticks, duplicates, offsets and priorities.

A second set of 180 views compares Java's `EntityFluidInteraction`
with the [Rust current calculation](../../src/fluids/engine/current.rs)
for players, dropped items and experience orbs. The 540 contacts check
water and lava depths, eye immersion and resulting velocities. Native tests
exercise two current applications per item tick, one per orb tick and
a loaded chunk edge. The live player still uses separate movement and
exposure checks. These comparisons do not cover whole trajectories in
moving water or lava.

Owners supply a block lookup returning `None` beyond the supported view.
Apply each `FluidUpdate` in order. It includes the resulting fluid
notifications. Additional calls to `neighbor_update` are for external changes.
The standalone `FluidTicks::drain_due_where` filters ineligible chunks.
The live owner maintains one queue per chunk and saves dirty queues even
when empty.

## Seeded chunk fluid promotion

In `config/canvas-server.yml`, `chunk-system.fluid-post-processing-algorithm`
controls the first fluid pass over a seeded chunk's `PostProcessing` offsets.
The [owner](../../src/play/world/liquid/post.rs) considers the inner 3×3
chunks of a new 5×5 view with fluid tables installed. Each needs a loaded,
writable one-chunk border. The outer ring waits for a later view. Standalone
generation, flat worlds and copied saves skip this pass.

| Mode | Behavior |
| --- | --- |
| `VANILLA` (default) | Read each marked position in section and list order, including duplicates, and tick any fluid there immediately. |
| `FILTERED` | Before the first tick in each chunk, discard sources that fail the [Canvas flow test](../../src/fluids/engine/post.rs). Keep flowing fluids. |
| `DISABLED` | Skip the immediate fluid ticks. Existing scheduled `fluid_ticks` still run. |

The [chunk writer](../../src/chunk/post.rs) removes the processed liquid
offsets and keeps any deferred shape offsets. Where those remain, it writes
`rustolia:fluid_post_processed` to prevent replay after reload, including
for waterlogged blocks. General shape updates and bubble columns remain open.

[FluidFilter.java](FluidFilter.java) and the [Rust replay](../../src/play/world/liquid/post/tests.rs)
matched 169,362 decisions, with 27,013 retained and 142,349 rejected.
Cases cover 35,524 static target states, 13,353 fluid-bearing origins and
560 directional layouts, including the two-source shortcut. A separate
owner test uses a constructed seeded save to check all three modes, water
crossing a chunk edge, a waterlogged slab, a saved lava tick and reopening
under `VANILLA`. A second owner test promotes an overlapping view before
its neighbors arrive. A malformed incoming column and a held write token
both leave the pending offsets and saved block and fluid delays intact.
After a successful retry, the offsets clear and both clocks advance
together. The test also checks that a stopped executor rejects a new view.

These tests use the registry and fluid exports above. The owner tests
also need the climate and terrain snapshots.

```sh
./gradlew --quiet --no-configuration-cache -I parity/climate/dump.gradle :canvas-server:rustoliaClimateDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/dump.gradle :canvas-server:rustoliaTerrainDump
cargo test --locked --lib fluid_post_ -- --ignored
```

## Scheduled fluid order

The [owner](../../src/play/world/liquid.rs) advances fluid clocks before
scheduled blocks run, then collects due fluid ticks after the block pass.
Water requested by a newly opened trapdoor retains its full five-tick
delay. A due request still blocks a duplicate during the block pass.
Fluids have their own limit of 65,536 dispatches per region tick.

The [region index](../../src/play/world/level_ticks.rs) uses the same
ordering rules as [scheduled blocks](../redstone/). Each chunk orders
ticks by deadline, priority and insertion order. Only the first due
request of each eligible chunk competes across chunks, by priority and
insertion order. Source and flowing variants can coexist at one position.
Repeating the exact fluid at that position preserves the pending request.

Saved `fluid_ticks` retain their relative delays until first activation.
The [holder](../../src/holder/readiness.rs) preserves that first promotion
order through suspension and reentry. This matters when two saved queues
have identical priority and insertion order after unpacking. Newly scheduled
water counts down even in a loaded chunk outside block-ticking range.
A write in the chunk or an immediate neighbor defers the advance. In the
[boundary case](../../src/play/world/tests.rs), seven passes take a
five-tick request to two ticks overdue without spreading. After reload
it stays at −2 while a new request counts down to +2. The front crosses
the boundary on the first eligible pass. Removing the source eventually
empties both saved queues.

The [owner regression](../../src/play/world/level_ticks.rs) checks a writer
spanning first activation. Its queues register in promotion order while
their clocks remain held. Another column loses its last view while its
generated chunk stays resident. Live water and observer requests become
overdue together, while the two saved requests still show 50 ticks.
The unwatched column stays out of block queries and cannot spread water.
Reattaching recovers the live queues. Retiring the generated chunk clears
their registration and the holder's first activation.

[FluidOrder.java](FluidOrder.java) runs Canvas `LevelTicks<Fluid>` and
`LevelChunkTicks<Fluid>` on two 25-chunk grids. The
[owner replay](../../src/play/world/liquid/order.rs) matched 462 dispatches
and 1,970 packed entries across 148 frames. The 518 requests include 56
duplicates. Each frame compares dispatch order, then the type, delay,
priority and order of the remaining entries. Cases include zero and
partial budgets, overdue work, reloads, and region splits and merges
with clock offsets of +337 and −71 ticks. Water and both lava speeds
share one deadline using Canvas delays of five, ten and 30 ticks.
The final case exercises two saved queues in the same hash bucket,
including repeated promotions before either can dispatch.

For rising, non-falling lava, `LavaFluid.getSpreadDelay` multiplies the
delay by four on three of four draws. The [live flow pass](../../src/play/world/liquid.rs)
now draws from the [worker's level stream](../../src/play/world/farming/precipitation.rs)
shared with scheduled fire. Worker seeds and thread assignments vary by
process. The queue comparison supplies requests and holder transitions.
It does not run fluid callbacks or compare live random sequences.

The [Java client](../play/LocalClient.java) pauses random ticks while
testing buckets and the excavated channel. This keeps grass from spreading
to the exposed dirt during the packet checks. The client still observes
scheduled water flow, lava turning to obsidian and the fizz event.

The model covers flowing liquids and ordinary waterlogged states.
[Lava ignition](../farming/#lava-ignition) runs in the random block pass.
The live server uses the default cap. Timing during concurrent writes,
view changes and requests between holder promotion and the owner pass
still needs direct Java comparison. Bubble columns, complete fluid events
and general block survival updates remain open. Collision for dynamic
blocks uses empty-world shapes.
Water-washed ordinary blocks are reported for loot processing by the owner.

## Cauldron containers

[CauldronTrace](CauldronTrace.java) calls the compiled Java
`BlockState.useItemOn` with a real player inventory. Its isolated server level
supplies the fluid above the cauldron and records sound calls. The mocked
Bukkit event factory accepts the requested level changes and passes through
the default bucket results. No server or save is opened.

The [comparison](../../tests/fluids_cauldron.rs) checks eight cauldron states
and six inventory setups. The bucket and bottle cases cover five overhead
block states and nine held stacks. Washing adds six dyed armor types,
16 colored shulker boxes, 32 patterned banners and four controls. Rust matched
Java in all 4,944 interactions, including 702 exchanges, 288 blocked
underwater pours, 108 armor washes, 288 box washes, 576 banner washes
and 2,982 cases that leave the click for the normal item path.
The test compares the change reason, resulting state, sound ID, all 41
player slots, item components and 126 overflow drops.

Each of the 16 banner colors carries a custom name and either one or three
layers. Washing removes only the last layer on one copy. A plain banner
leaves the cauldron unchanged. Both game modes cover single banners,
stacks of three and both hands. In 192 mixed inventories the cleaned copy
joined a matching stack of 15, leaving a different design untouched. Full
survival inventories produced 96 banner drops. Full creative inventories
kept the held stack and produced no drops.

The [Java socket client](../play/LocalClient.java) washed a three-layer
white banner in survival. The water fell from level three to two, and
the purple creeper disappeared. The cyan bottom stripe and red rhombus
remained in order. The client checked both block corrections and saw
the same banner and water level after restart. The
[restart test](../../tests/play_parity.rs) also verified the player and
chunk saves after each session.

[Owner tests](../../src/play/world/liquid.rs) separately check stale levels,
an intervening waterlogged block, bucket cancellation and replacement.
The [socket test](../../tests/play_parity.rs) checks eleven exchanges and
the saved cauldron level. It verifies both block corrections when filling
an already full cauldron. An offhand bottle use interrupts a main-hand
drink. A [native hook test](../../src/play/game/buckets/tests.rs) covers
overflow drop cancellation, replacement, pickup delay and the absence of
a thrower. The Java comparison checks the overflow stack only. The Rust
path covers ordinary water bottles and water, lava and powder snow buckets.
Washing retains supported metadata on armor, empty colored boxes and
banners. Filled boxes, custom potion components and statistics remain
outside this comparison.

## Cauldron contact

[Players](../../src/play/game/hazards/cauldron.rs) and
[mobs](../../src/mobs/environment.rs) share a
[contact check](../../src/fluids/containers.rs) against the cauldron shape
and its contents. It samples the current body bounds. A fast crossing
between samples can miss contact that Java's swept movement detects.

By default, extinguishing consumes one level and turns any remaining
powder snow into water. A cancelled level change leaves the entity
burning. The [player path](../../src/play/world/liquid.rs) checks spawn
protection and the world border. The
[mob path](../../src/play/world/mobs/cauldrons.rs) requires `mob_griefing`
and rechecks the level after earlier mobs in the same tick. The native
tests cover lava damage, the surface boundary and vetoes for both
players and mobs, plus creative and spectator behavior.

To repeat the release 50 manual Java client check, use a disposable flat
survival world with `natural_health_regeneration` off and `random_tick_speed`
zero. Place lava, level-one water and level-three powder snow cauldrons
at Y 64. Teleport the player to the center of the lava cauldron at
Y 64.9375, then to each center at Y 64.25 in the order lava, water,
lava, powder snow. Wait over 20 ticks in water before returning to lava.

The surface caused no damage. The two descents into lava reduced health
from 20 to 16 to 12. The client heard two burn sounds and two extinguish
sounds. After moving clear and restarting, the player was still in
survival at 12 health with no fire. The lava was unchanged, the water
cauldron was empty and the powder snow had become level-two water.

## Precipitation and plugins

[Precipitation](../../src/play/world/farming/precipitation.rs) can fill exposed
cauldrons when random ticks run. A separate flat-world Java client observed
levels one through three in rain at `random_tick_speed` 65536. Clear weather
and speed zero produced no change. A glass roof kept the next cauldron
empty. Rain left a layer of powder snow intact. All four sampled blocks
matched the Anvil save and the chunk packet after restart. A unit test
covers the snow and rain thresholds.

For a controlled snowfall check on release 53, only the central chunk's
biome palette in a fresh flat world was changed to `minecraft:snowy_plains`.
With `random_tick_speed` set to 4096, the JDK 25 client watched four
cauldrons at Y 64, Z 39. Clear weather left X 36 empty and X 39 at one
level of powder snow. During the storm, X 36 filled through levels one,
two and three, and X 39 advanced through two and three. X 37 stayed
empty under glass at Y 66 while a snow layer formed on the glass. X 38
retained two levels of water.

All six observed states survived restart. Both Anvil saves agreed on all
1,280 blocks across Y 63 through 67 in that chunk. This single run leaves
natural biome generation, fill rates and the exact column selection
sequence unverified.

The plugin launcher test runs
[EnvironmentProbe](../plugins/host/EnvironmentProbe.java) in a separate
JVM. Its `CauldronLevelChangeEvent` listener checks that
`NATURAL_FILL` has no entity, changes the proposed water level from one
to two and cancels `EXTINGUISH` for a player and a pig. For a synthetic
`BANNER_WASH` event, it checks the player and proposed empty cauldron
before cancelling. A request for a block outside the owner's region is
rejected before the listener runs. These checks use a simulated world
independently of the live client tests.

The [live plugin test](../../tests/plugin_launcher.rs) runs
[GardenGuard](../plugins/fixture/GardenGuard.java) through the JVM host.
Its `CauldronLevelChangeEvent` listener edits a water bucket pour from
level three to two while the live block stays empty, then cancels a
bottle fill. A second pour stops at `PlayerBucketEmptyEvent` without a
level event. The [survival client](../plugins/host/LauncherClient.java)
checks the sound, block updates, held items and click corrections.
After shutdown the test verifies level two in the saved chunk and an
empty bucket, a glass bottle and an unused water bucket in the hotbar.
