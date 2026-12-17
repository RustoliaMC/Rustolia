# Live Java 26.3 terrain

This branch uses the [CrabGen engine](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/engine.md)
for **new, unblended terrain** in the normal Overworld with structures
enabled or disabled. Cargo pins the revision and enables only the Java 26.3 provider.
The engine runs in Rustolia's generation workers. It does not start a JVM,
run simulation ticks or own the save.

## Prepare the two inputs

Keep game files, snapshots, reports and trial worlds local. Use disposable
test worlds while evaluating this branch.

1. Prepare the usual Rustolia registry, gameplay and generation snapshots
   with `scripts/start-rustolia.sh --prepare-only` in a shell with Bash,
   Cargo and JDK 25. The host still needs its snapshots for later stages.
2. In a separate CrabGen checkout at the revision in
   [Cargo.toml](Cargo.toml), follow the [version data guide](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/version-data.md).
   Place your stock bundle at `test/vanilla/vanilla26.3server.jar`. From
   that checkout run the following with Python 3.10+ and JDK 25 available.

```sh
python test/vanilla/prepare_data.py --version 26.3 --reports
python test/vanilla/prepare_data.py --version 26.3 --verify
```

Set `CRABGEN_DATA_263` to the absolute path of the resulting
`test/runs/data-dev/26.3` directory. Alternatively place that directory
under the name `crabgen-26.3` beside the resolved `vanilla.bin`.
For eligible profiles a missing, modified or incompatible cache fails
during binding. Do not point this at a 26.4 cache.

## Try a fresh world

In a fresh server directory, put the following in `server.properties`
and launch with `rustolia server <directory>`. The loopback integration
tests create their own temporary offline fixtures.

```properties
server-ip=127.0.0.1
level-type=minecraft:normal
level-seed=12345
generate-structures=false
view-distance=2
simulation-distance=2
```

An existing world's recorded profile controls subsequent generation.
Loading a saved full chunk preserves its contents. Set
`generate-structures=true` before creating a fresh world for the
structure-enabled path. Blended requests, other presets and dimensions,
and custom generators retain the host implementations. Full Java parity through
decoration and activation is open.

## Execution and diagnostics

The [adapter](src/generation/crabgen.rs) resolves complete block states
and biome names against the loaded registry at startup. Each engine
request supplies the pristine 3 × 3 quart neighborhood internally.
The [bridge](src/generation/live.rs) caches immutable terrain per generator
in 16 shards with up to 1,024 completed inputs. A miss runs outside the
shard lock. Concurrent misses share a per-coordinate result. Separate
generator instances and blended inputs cannot reuse this cache.

For the normal `trial_chambers` profile, the same provider plans starts
for every owner within eight chunks of a terrain input. The dedicated
4,096-entry start cache shares completed owners, including empty ones.
An input needs all 289 results. CrabGen checks that unknown traversal
order cannot change the density contribution. Ambiguity fails the
request. Rustolia still places the pieces and writes structure metadata
through its own plan. Other structure profiles and blended inputs keep
their prior decorator.

Fresh inputs retain the terrain-stage ocean floor and world surface.
The two arrays share one allocation. The additional surface costs 512
bytes per cached input. Explicit `WORLD_SURFACE_WG` placement uses that
snapshot even if a tree has since raised the canopy. Ordinary live surface
and water-depth checks keep reading the mutable grid. Existing full chunks
cannot reconstruct a missing historical height from their current blocks.

Ore, disk and other generation-floor checks use the original floor even
if an earlier feature raises the live floor. Using the later floor for
the ore height test can change the number of random draws. Magma placements
also mark the position immediately above, preserving the insertion order.

Placement filters reuse the bound seed's 26.3 biome resolver across
source grids. At block (172568, 52, 292) with seed 0, the direct 26.3
calculation selects quart (43141, 13, 73). A different distance sum
order can change both X and Y.

For icebergs on the bound path, keep both random draws that make a
53-bit double. Reuse the [bounded rotation](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/icebergs.md)
for each ellipse. A one-bit change at an ellipse boundary can shift
the following random draws.

For each new tree, [exposed faces](src/terrain/ore/vegetation/tree/edges.rs)
visit the occupied block first and its neighbor second. In bound terrain
the two visits can request a leaf, sand or gravel tick and a separate
fluid tick. A waterlogged leaf at distance one from a log still requests
water. Wet mangrove roots can request water from either side. A water
source above magma or soul sand also queues a separate water block tick.
The saved generation queues keep the first request at each
position for each registry key, with delay zero. The full frozen square
still differs in tree placement, tick membership and order.

Rustolia still plans decoration windows, applies features, promotes chunks,
runs lighting and activation, dispatches callbacks and saves on its usual
paths. Ordered terrain offsets precede feature postprocessing, including
duplicate offsets and marks later overwritten by a feature. A boolean
projection of these offsets never creates a second set of events.

On an in-place Java mount with this provider and no separate liquid
promotion, [terrain activation](src/play/world/terrain_activation.rs)
prepares tick queues off the region owner. For a generating player view
or forced window, only the inner 3 × 3 columns can qualify. Each target
requires nine editable images. The owner rechecks all nine identities
before installing replacements or exposing snapshots. A stale publication,
active writer, incomplete neighborhood or unsupported transition leaves
the original marks intact. Stored chunks, plugin loads and standalone
send tiles retain their existing paths.

[Fresh activation](src/generation/crabgen/activation.rs) initially tries
each eligible column in X-fast order. A callback into another eligible
column joins their plans. A worker replays the whole group from the
original snapshots, so earlier requests keep their place even when a
receiver already had a plan. Nine columns allow at most eight joins.
[Staging](src/chunk/post/activation/window.rs) validates block changes,
ordered ticks and destination ownership. Each destination keeps existing
saved ticks and appends only new keys. Before publishing any replacement,
the owner checks every read neighborhood and obtains all destination
write guards without waiting. An unavailable guard defers the group.
A fresh column with exactly 24 empty rows may receive callbacks from
a verified adjacent change. An unchanged receiver stays out of the
publication and dirty lists. It cannot initiate a plan of its own.

On player movement, an old view can provide immutable neighbors. A
previously visible target can receive a queue-only update when it still
holds the original generated image, the same publication is resident,
no unsaved write is pending and both queues are idle before unpacking.
A concurrent light publication can replace neighboring images. When
an image in the read set changes on the same holder, the worker plans
again from the visible snapshots at most once. The owner still checks
all nine identities. A changed target loses its fresh-image eligibility.
The owner discards any idle fluid cache so the revised saved ticks load
together. Active queues and visible changes requiring client updates
remain deferred. This does not retroactively activate saved worlds.

This revision clears marks and appends ticks to validated snapshots. The [verified rule subset](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/activation-26.3.md)
covers confined source water, supported solid blocks, gravel, sand and
attached glow lichen. [Wet lichen, grass and snow](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/wet-26.3.md)
have separate support checks. A waterlogged lichen can support confined
water nearby and request its own water tick. Unsupported snow or a
changed grass state still defers the column. [Confined lava](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/supports-26.3.md)
needs five blocked spread directions. A wet face, unknown support or
flowing lava keeps its marks. The [bubble pass](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/activation-bubble-26.3.md)
can also install downward columns over magma. A repeated mark
can revisit a newly written column and queue both a bubble block tick
and a water tick. The two requests use separate keys. The host checks the
before and after states, their support, all affected positions and the
ordered tick requests on private images before publication. A
[boundary column](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/bubble-edge-26.3.md) can schedule water,
gravel or sand in a linked neighbor. Missing destinations, unknown
callbacks and unsupported transitions keep the original marks.
Queue planning does not run any scheduled ticks.

An [enclosed water opening](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/water-26.3.md)
can receive one level of flowing water. Host staging verifies the
original twelve cells, a single marked source, an unmarked interior
target, the ordered requests and prior queue keys. The normal setter
invalidates light and refreshes the four live heightmaps. In the
structure-free square the owner at (1027, 1031) matched all four
frozen trials for states, biomes, marks and both queues. This includes
three incoming ticks from the east. Other geometries can remain pending.

[Dry glow lichen](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/lichen-26.3.md)
can lose a face when the supporting block is air. The planner reads
all six neighbors of the marked position. Later marks see the reduced
state. Staging rejects new faces and waterlogged changes. Partial loss
preserves light and heightmaps only when both states have matching
predicates. Loss of the last face replaces the block with air through
the normal setter. The structured chamber had both cases at its
northern neighbor (1022, 1028), with a repeated visit at Y −30.

Fresh mushroom patches provisionally allow dark placement over solid
supports. They record a mark at each successful write. The
[lit transition](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/mushroom-26.3.md#rust-survival-check)
checks marked mushrooms against raw sky and block light from the same
3 × 3 snapshot. Failed checks replace the mushroom with air when all
neighbor callbacks are supported.
The normal block setter invalidates cached light and repairs heightmaps.
This can match the activated result even when Java rejected a candidate
during placement. The interleaving of light publication and feature
placement remains unverified. Unmarked decorator writes are preserved.

`WorldAccess::crabgen_metrics()` samples the current generator without
loading or pinning a chunk. It returns `None` for an expired world or
unbound profile. The seven fields in `TerrainMetrics` distinguish
completed start owners, accepted starts, terrain cache fills, ordered
marks, decorated outputs, active computations and peak parallelism.
The first two counts remain zero on a structure-free binding. Separate atomic reads can
observe concurrent activity. The owner can discard decorated outputs.

`WorldAccess::peak_stream_queue()` reports the sampled peak of accepted
terrain and plugin jobs awaiting their first worker pickup in this world.
Immediate handoff counts as one. Failed sends, tile waits, active workers
and owner callbacks are excluded. Sampling just after a successful send
may miss jobs already dequeued or count one in the middle of pickup.
It returns `None` after the world expires. Player tests report the peak at
delivery. The parallel and square tests report it after the last callback
or window. Compare fresh worlds to avoid carrying over previous demand.

## Reproduce the checks

Run the first group from the Rustolia checkout after preparing both inputs.

```sh
cargo test --locked --release -p rustolia --lib terrain::ore::common::terrain_updates::
cargo test --locked --release -p rustolia --lib -- chunk::post::activation:: play::world::terrain_activation:: --include-ignored
cargo test --locked --release -p rustolia --lib generation::tests::sparse_feature_batch_preserves_order_and_duplicates -- --ignored
cargo test --locked --release -p rustolia --test crabgen_live -- --ignored --skip square:: --nocapture --test-threads=1
```

The [player test](tests/crabgen_live.rs) uses protocol 777 over loopback,
crosses a boundary, edits a full chunk from the owner and verifies the
region contents after restart. The [overlap test](tests/crabgen_live/overlap.rs)
submits normal and urgent loads from one owner, cancels a separate queued
producer, verifies the shared edit and checks a stale handle after shutdown.
The [parallel test](tests/crabgen_live/parallel.rs) crosses four regions.
It compares all nine published chunks with one request at a time and nine
in flight. Both schedules should fill exactly 49 pristine terrain inputs.

Run the [boundary test](tests/crabgen_live/edge.rs) on its own with

```sh
cargo test --locked --release -p rustolia --test crabgen_live -- --ignored --exact edge::frozen_edge_callbacks_survive_restart --nocapture
```

Set `CRABGEN_EDGE_CAPTURE_263` to a new directory to keep both sessions.
The test checks seven bubble blocks in the packet, four block ticks and
33 fluid ticks at (1036, 1015), and six fluid ticks at (1037, 1015).
The eastern owner must keep three incoming requests ahead of the three
local requests on disk and after restart.

Set `CRABGEN_CAPTURE_263` to a new directory under `target/` for optional
evidence. The frozen player test creates `cold/` and `rejoin/` there. Each has
`client.46.bin` (the packet payload), `owner.nbt` (the full chunk before
any test edit), `window/X.Z.nbt` (nine resident columns before each edit)
and `persisted.nbt` (read back after shutdown). The directory must have an
existing parent. No existing file or directory is replaced.

For newly promoted bound chunks, registered block entities without a
packing flag acquire `keepPacked: 0b`. An unopened loot chest omits its
empty `Items` list and retains the loot table and seed. Existing flags
and unresolved placeholders are preserved. Reading a stored preview
or a saved full chunk never adds this field.

On the bound path a cold ocean ruin uses the generation-time ocean floor
at the origin of each layer. The depth scan still sees earlier writes.
This prevents gravel placed by an earlier layer from raising the next
one. Mineshaft crossings encode direction `D` as a byte. The saved
corridor flag `hps` can still differ when another owner places the
cave spider spawner.

The frozen scenario takes a minimum-strength scheduler ticket and pauses
the region before login. It verifies that the target is inaccessible
and the generator counters are unchanged. The player is still the first
request for terrain. Before editing and again on disk and after restart,
the pilot at (1024, 1024) must have no remaining marks, eight gravel ticks
and two water ticks in the order and with the delays from frozen Java.
The other player test keeps the normal clock running. Its block queue
can already have advanced by the time a packet arrives. The frozen test
cannot establish subsequent simulation behavior.

The [movement test](tests/crabgen_live/retained.rs) starts at (1026, 1024)
and steps west, east and west again. It checks the retained (1024, 1024)
queues after every step and on disk after a marker edit. The overlapping
column (1026, 1023) must preserve all five bubble blocks and 19 water
ticks. During a checkpoint the loopback peer continues acknowledging
network batches while the server waits for all sessions to save.

The [second frozen player](tests/crabgen_live/bubbles.rs) arrives in
chunk (1026, 1023) and checks the five bubble replacements and all 19
water ticks against the stock square controls. Set
`CRABGEN_BUBBLE_CAPTURE_263` to its own new directory to save both
windows. The tests use independent temporary saves. Compare the nine
columns under each `cold/window` with the
[window checker](https://github.com/RustoliaMC/CrabGen/blob/bb0ba59f7150ac50b93a4e8e5c8b201bcff40f21/docs/project/window-26.3.md),
passing `--center 1026 1023` for the second location.

The [departure test](tests/crabgen_live/departure.rs) admits two clients
at adjacent centers, observes outstanding terrain work, then closes one
socket before publication. The remaining player receives the target and
verifies an owner edit after restart. The server can finish work for the
disconnected player before observing the socket close.

The [in-flight tests](tests/crabgen_live/running.rs) cover a stop while
the first terrain worker is active and replacement of an empty holder.

```sh
cargo test --locked --release -p rustolia --test crabgen_live -- running:: --ignored --nocapture --test-threads=1
```

The first test requests executor shutdown before the required 25 inputs
are ready. A worker can finish the current batch. The callback reports
failure and the target must remain unpublished and absent from disk.
The second test retires and recreates an empty holder during a forced
request, adds a second pin one chunk east and withdraws the first.
An urgent overlapping request edits the target. Both windows together
must produce 30 decorated columns from 90 inputs and retain the edit
after the last pin retires. The test reacquires the edited column with
generation disabled in the same mount. It verifies region ownership,
unchanged input and decoration counts, a second retirement and the edit
on disk. A pin withdrawal can allow in-flight work to finish. The
[separate publication test](#replacement-after-activation-planning)
replaces a populated neighbor between planning and commit.

For the pre-decoration comparison, capture `pilot negative square zero`
with the [stock probe](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/reference-26.3.md).
Set `CRABGEN_TERRAIN_263` to the absolute output directory containing
`pilot.bin` and its companion files, then run the isolated library tests.

```sh
cargo test --locked --release -p rustolia --lib generation::crabgen::shadow:: -- --ignored --nocapture --test-threads=1
```

These checks compare terrain states, quart biomes, both world-generation
heightmaps, projected flags and ordered updates after conversion to host
storage. Engine tests cover block-resolution biome lookup and additional
live heightmaps.

## Trial chamber packet and restart

The [trial test](tests/crabgen_live/trial.rs) enables structures in
both the temporary save and server properties. Include the structure
snapshots from [the snapshot manifest](scripts/rustolia-snapshots.sh).
Set `RUSTOLIA_DATA_DIR` to their parent if they are outside the usual
location. Set `CRABGEN_STRUCTURES_263` to the directory containing
`trial.structures.nbt` from the [26.3 stock controls](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/structures-26.3.md)
for complete start and reference comparison. Without that optional
capture, the test checks selected fields, the vault and piece count.
Set `CRABGEN_TRIAL_CAPTURE_263` to a new directory under `target/` to
record the two packets, owner windows and saved records.

```sh
cargo test --locked --release -p rustolia --test crabgen_live -- --ignored --exact trial::frozen_trial_chamber_reaches_player_and_survives_restart --nocapture
```

At seed 12345 the player joins in (1022, 1029). The first packet must
contain the north-facing ominous vault at (16361, −23, 16475). The owner
must have its configured key and loot table, one chamber reference and
a 256-piece start. Cross the west border, return and verify the same
checks after persisting a separate edit and reopening the world.

[Fresh preview promotion](src/generation/live.rs) adds a `keepPacked`
zero byte for a registered block entity without that field. Existing
flags, deferred placeholders and records read from disk stay intact.
Both cold and reopened captures matched the two frozen Java controls
on all 36 typed block entity records by position in that 3 × 3 window.
Four chunks list those records in a different order.

## Frozen owner square

The [square test](tests/crabgen_live/square.rs) takes a separate forced
ticket for each requested 5 × 5 window. It captures each inner 3 × 3 on
a paused owner. Four separate fresh saves keep same-pass requests
disjoint. Only the selected columns are written to the capture directory.
This tests the forced path independently of the player packet checks.

Set `CRABGEN_SQUARE_CAPTURE_263` to a new directory under `target/`.
Set `CRABGEN_SQUARE_STRUCTURES_263=1` for a fresh structure-enabled
save in each pass. Leave it unset for the default structure-free run.
Use the [structured comparator](https://github.com/RustoliaMC/CrabGen/blob/3c15951663ad59b169ed4ae32d3d7d0897bd95d2/docs/project/structure-square-26.3.md)
with matching frozen controls. For each structured pass the test
checks that the owner cache supplied at least the union of the required
radius-eight neighborhoods and records accepted starts.

The default capture spans 32 × 32 chunks, X and Z 1008 through 1039 at
seed 12345. For a smaller preview, set `CRABGEN_SQUARE_SIDE_263` to an
integer from 1 to 32. Set `CRABGEN_SQUARE_SEED_ZERO_263=1` for seed 0
centered around the origin. With that setting, side 32 covers −16 through
15 and side 3 covers −2 through 0 on both axes.

```sh
cargo test --locked --release -p rustolia --test crabgen_live -- square::frozen_forced_owner_square --ignored --nocapture --test-threads=1
```

Compare the flat directory of `X.Z.nbt` files with the matching frozen
[reference squares](https://github.com/RustoliaMC/CrabGen/blob/3a4529c7028d0a54626ec0b543e95c0806e4cfd7/docs/project/square-26.3.md).
The test checks capture integrity. Use the independent comparator to
measure agreement with stock.

## Public engine contract

Use the [0.2 generation contract](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/integration-contract.md)
and the [engine-only consumer](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/crates/crabgen-reference/src/main.rs)
at this branch's Cargo revision. The adapter checks capabilities at
binding before admitting workers, including the required structure
operations. It accepts partial activation and calls the bound planner
on immutable inputs. Missing or unsupported transitions retain the
original work. An unexpected engine error rejects the private batch
before owner dispatch and remains accessible through the I/O error.
The cache path is retained with `crabgen_engine::open_data` failures. The
underlying engine error and its classification remain accessible through
the source chain. An inaccessible cache stops admission. Repair corrupt
inputs or missing reports before trying again.

The shared terrain and start caches keep successful values only. When an
input fails, callers waiting on the same attempt receive the same typed
cause via `std::error::Error::source`. A new request can recompute that
coordinate. Revalidate demand and inspect `Error::class().retry()` first.
A sampled light level above 15 requires correcting the caller's input.
Supplying more neighbors does not fix an invalid value.

```powershell
cargo test --locked --release -p rustolia --lib -- terrain_cache_ out_of_range_light --test-threads=1
```

The branch still uses the transitional biome zoom and iceberg helpers.
Live feature placement, lighting, population and tick execution remain
host responsibilities while their replacement is in progress.

Measure the stage calls and host conversion separately from live movement.
The performance control requires the local registry, verified data cache
and pilot terrain capture. The live tests print callback latency, tick
samples and cancellation timing. These are diagnostics for the build and
machine under test.

```sh
cargo test --locked --release -p rustolia --lib generation::crabgen::shadow::performance:: -- --ignored --nocapture --test-threads=1
cargo test --locked --release -p rustolia --test crabgen_live -- --ignored --skip square:: --nocapture --test-threads=1
```

## Adjacent tree histories

The [stock forest comparison](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/forest-26.3.md)
covers two sources of leaf litter in seed-zero terrain. Run the host
control with the same version data and terrain inputs as the other
shadow tests.

```sh
cargo test --locked --release -p rustolia --lib -- generation::crabgen::shadow::history:: --ignored --nocapture --test-threads=1
```

The [test](src/generation/crabgen/shadow/history.rs) checks the three
stock placement orders, sampled sites and random counts. An independent
full-feature case at (34, 89, −176) starts from the same ground state.
Both windows first draw X 34 and Z −176. The northern replay sees a
floor at 89 and the southern sees one at 94. Only the first grows a
five-log birch. The combined 5 × 6 history grew the whole tree twice.
These tests use private copies and never publish a result to a holder.

The same command also checks the engine's ordered source plan against
one serial mutable grid. It runs the isolated and ordered forest cases,
then replays all features from 12 sources over 30 columns and 16 sources
over 36 columns. The last run used 13 batches, three with two simultaneous
sources. It compares every state, biome, update flag and ordered effect in
each touched column, including the partial outer ring. The test routes
effects to the receiving column and lets a later write remove an earlier
room entity. The plan only runs in the test. Live decoration still builds
independent windows for adjacent destinations.

A one-chunk movement control retains 81 columns from the first 49
sources, adds the missing eastern strip and checks the updated results
against a continuous history. A second control visits the two birch
sources in both orders. Both use isolated, discardable inputs.

To include two stock forest orders, prepare the seed-zero Java 26.3
[recordings](https://github.com/RustoliaMC/CrabGen/blob/57cff6ca567a3060f327dcd886399cec96cb4bf1/docs/project/feature-order-26.3.md)
and set `CRABGEN_ORDER_263` to the absolute path of the resulting
`forest-order/evidence` directory. Set `CRABGEN_ORDER_CAPTURE_263` to a
new directory outside the save if you want the images for independent
comparison. Then run the history command above. Without either variable
the optional recording comparison is skipped.

Each recording and a control traversal with X advancing fastest use
the same 81 input columns. The center 25 outputs contain blocks, quart
biomes and requests for block ticks before activation. Compare each
replay against both stock saves. These observations cannot establish
the live ordering of a different request.

## Mounted block and fluid updates

Use the [stock control](https://github.com/RustoliaMC/CrabGen/blob/36e13523c743f15b9e62cb9e9eb2cff60a27241e/docs/project/scheduled-ticks-26.3.md)
to distinguish a generation request from its later dispatch. With
the local Java registry, fluid snapshot and generation cache in place,
run the ignored test on a disposable primary Java mount.

```sh
cargo test --locked --release -p rustolia --lib -- mounted_generated_ticks mounted_grain_dispatch --ignored --nocapture --test-threads=1
```

The test prepares three block and three fluid requests with CrabGen,
then replaces the lower bubble quietly before mounting. The owner is
paused for explicit simulation passes. In-place Java water and bubble
block requests wait for a dispatcher with fluid notifications and for
the immediate writer neighborhood to clear. The test checks the
resulting water and outlet, then closes and reopens the save to detect
duplicate effects. Ordinary detached copies remain outside this path.

Ordinary, normal-priority sand and gravel requests over a verified
solid floor are consumed on their due dispatch turn. Keep the original
entry until both the live block and support have been rechecked. The
stock control covers supported grains over stone, the bubble and outlet,
including ordered fluid follow-ups through tick 10. A missing or
unknown floor, a changed request, unavailable simulation or an
undispatched leaf update keeps the protected record. No falling entity
is created on this path. Falling behavior over open space remains
unqualified.

## Replacement after activation planning

Use the same local inputs as the mounted check to run the
[publication test](src/play/world/terrain_activation/commit_guard.rs).

```sh
cargo test --locked --release -p rustolia --lib prepared_edge_rejects_replaced_receiver_before_owner_publication -- --ignored --test-threads=1
```

This test delays the center ticket until the prepared view is waiting
at the owner. It retires the east holder and edits its replacement through
a plugin request. The original pair would have promoted a bubble and
delivered six water requests to the east. Releasing the center ticket
must preserve the edit, both queues and both sets of source marks.
A normal retry and checkpoint check that the stale plan stays rejected.
The delay is controlled through admission to make this race repeatable.

## Isolated lower rock placement

The history suite runs seed-zero sources (3, −12) and (3, −11) alone
and in both orders on one 3 × 4 carved snapshot. It enables only the
three lower granite, diorite and andesite slots in step 6. It checks
every changed coordinate below Y 64 against the single-source winners,
the total counts and a digest from two stopped Java 26.3 saves.

For a row-by-row comparison, set `CRABGEN_ROCK_263` to the absolute
path of `forest-order/rocks.tsv` from CrabGen's `live263_order.py --verify
--rocks test/runs/live263/forest-order/rocks.tsv`. The two recordings
must have opposite orders for this pair. The test still checks the
pinned digest if the optional table is unavailable.

```sh
cargo test --locked --release -p rustolia --lib seed_zero_lower_rocks_observe_source_order -- --ignored --nocapture --test-threads=1
```

## World generation surface control

The isolated seed-zero grass test uses only step 9 slot 62 at the two
forest sources. It repeats the run with earlier writes over the sampled
origins. The terrain heights must remain 83 and 87 even when the live
surface becomes 88. Run the history tests with the two recorded orders,
then compare the full 25-column areas in CrabGen. Keep raw requests
and first retained tick keys separate.

The two recorded orders each reproduced all 2,457,600 block states,
38,400 quart biomes and 25 retained block tick queues of the corresponding
Java save. This evidence concerns a shared decoration grid with supplied
orders. The live server still has to coordinate neighboring source history.

## Two-source controls around the trial chamber

Use the verified 26.3 cache and registry and the terrain control directory
from the [contract tests](#adjacent-tree-histories). Recheck the
[stock positions and source order](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/trial-window-26.3.md#chamber-order-controls)
independently. The host tests use seed 12345 around (1022, 1029).

```powershell
cargo test --release --locked -p rustolia --lib -- generation::crabgen::shadow::chamber:: --ignored --nocapture --test-threads=1
```

Run the selected biome slots separately and together in both orders.
Southwest before northeast produced sand over 13 positions, 16 marked
cells and eight retained gravel requests in two destinations. The
second pair ended with diorite at both positions. The third used
terrain shaped by structure influence and produced regular lapis at
three positions. Northeast first reproduced the dirt, granite and
deepslate lapis in the live capture. These controls do not place
structure templates or change live scheduling.

## Snowy spruce replay

Use two Java 26.3 recordings with structures off, seed 12345 and
center chunk (1011, 1032). From CrabGen run
`python test/vanilla/live263_order.py --spruce` to extract and verify
the recordings. In this checkout point `$base` to CrabGen's `test/runs`
directory and set the registry, verified data and terrain variables
used by the other order tests. Use a new output folder under
`target/probes` each time.

```powershell
$env:CRABGEN_SPRUCE_263 = "$base/live263/spruce-order/evidence"
$env:CRABGEN_SPRUCE_CAPTURE_263 = Join-Path (Get-Location) "target/probes/spruce-control"
cargo test --locked --release -p rustolia --lib observed_feature_orders_snowy_spruce -- --ignored --nocapture --test-threads=1
```

Run the comparison from CrabGen with
`python test/vanilla/live263_order_host.py --spruce --host $env:CRABGEN_SPRUCE_CAPTURE_263`.
The host writes pre-activation blocks, quart samples and raw block
requests. The stock saves include promotion. Keep the difference in
stages visible when interpreting the comparison.

## Recovering a private boundary

The optional engine recovery API is exercised by the host tests. A
live owner still needs authenticated history and a snapshot of the
placement inputs. There is no recovery of server state from user saves.
Use the seed-zero forest controls and set `CRABGEN_ORDER_263` as for
the [observed order tests](#adjacent-tree-histories).

```powershell
cargo test --locked --release -p rustolia --lib feature_recovery_across_eastward_eviction -- --ignored --nocapture --test-threads=1
```

After 49 feature sources, the test drops 18 private inputs along the
eastern edge. The two recorded orders recover them using 46 and 38
source visits respectively. The x-fast control needs all 49. Continue
with seven new visits. Compare all 27 returned columns with serial
placement, then restore and compare all 90 after a second eviction.
The comparison includes ordered effects. Recovery cannot publish
writes, re-enqueue requests or advance the host's committed prefix.

## Shared placement around one trial chamber

Use the registry, terrain tables and prepared data above. Extract
both recordings using [the chamber controls](https://github.com/RustoliaMC/CrabGen/blob/561091f0d814ea7b7954603e3b71d732123d4096/docs/project/trial-window-26.3.md#reproduce-the-chamber-controls).
Set `$base` to CrabGen's absolute `test/runs` directory and choose
a fresh capture directory.

```powershell
$env:CRABGEN_CHAMBER_ORDER_263 = "$base/live263/chamber-order/evidence"
$env:CRABGEN_CHAMBER_CAPTURE_263 = Join-Path (Get-Location) "target/probes/chamber-control"
cargo test --locked --release -p rustolia --lib observed_chamber_feature_orders -- --ignored --nocapture --test-threads=1
```

For seed 12345 at (1022, 1029), run 49 complete host feature visits
on one 9 × 9 grid per recording. Both traces must have exactly one
trial chamber reference at each source. Other starts, mineshafts
and pending template spawns fall outside this control. Each capture
includes the 25 inner previews before activation, their blocks, quart
biomes and raw block requests. CrabGen's public `FeaturePlan` continues
to require structures off. This test calls the existing Rustolia
structure implementation and leaves production scheduling unchanged.
