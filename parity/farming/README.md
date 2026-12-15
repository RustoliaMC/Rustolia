# Farming, vegetation, snow, ice and fire

From the repository root, use JDK 25, assembled Canvas sources and a matching
[vanilla registry snapshot](../registry/). Each command regenerates its Java
trace in a temporary directory and replays it on a Rust region owner.
See the [live farming checks](../play/#farming) for packet and restart observations.

## Crop growth and farmland moisture

```sh
cargo test --locked --lib play::world::farming::comparisons::farming_growth_bonemeal_and_moisture_match_canvas -- --ignored --exact
```

The [Rust comparison](../../src/play/world/farming/comparisons.rs) passed
all cases from [FarmingTrace.java](FarmingTrace.java).

- **210 plots** cover all 30 registered states of wheat, carrots, potatoes,
  beetroot and torchflower crops in seven layouts. The test compares random
  tick eligibility and `CropBlock.getGrowthSpeed` across dry, moist, mixed,
  crowded and dark plots at a chunk corner.
- **2,520 paired trials** use 12 seeds per plot from `SplittableRandom(5023)`.
  Canvas ticks eligible crops, then restores the initial block and legacy
  random seed before calling `BoneMealItem.growCrop`. Rust matched both
  resulting blocks, bone meal consumption and all 5,040 subsequent
  `nextLong` values. Natural growth changed 302 crops. Of the 2,184 bone
  meal uses that consumed an item, 2,109 changed the crop and 75 left
  beetroot unchanged.
- **80 farmland ticks** call `FarmlandBlock.randomTick` at moisture 0 through
  7 with air or wheat above. Five water placements cover both allowed layers
  at the four-block boundary, two out-of-range positions and a waterlogged slab.
  The final block changed in 72 cases.

Mockito supplies sparse world and chunk reads, brightness 0 or 15, dry weather,
default farmland settings and Spigot crop modifiers of 100. It accepts event
writes without plugin intervention. The trace does not exercise Java tick
scheduling, light propagation or event cancellation.

## Bamboo

```sh
cargo test --locked --lib play::world::farming::bamboo::comparison::bamboo_placement_support_growth_and_bonemeal_match_canvas -- --ignored --exact
```

The [Rust replay](../../src/play/world/farming/bamboo/comparison.rs) matched
1,026 cases from [BambooTrace.java](BambooTrace.java) using the pinned
`BambooSaplingBlock` and `BambooStalkBlock` methods.

- **198 placements** cover every block in the bamboo support tag, a thick
  stalk and four invalid supports. With air, water or lava at the target
  and air or either stalk age above, Canvas accepted 54 placements.
- **234 shape updates** compare survival and the returned state for all
  13 sapling and stalk states. Unsupported saplings broke immediately.
  Stalks requested 108 one-tick rechecks. Of 24 direct callbacks, 12
  destroyed the stalk and 12 retained it.
- **274 natural trials and 296 bone meal uses** compare tick eligibility,
  consumption, the next random long and every final cell in the column.
  Natural growth changed 70 columns and 185 cells. The 229 uses that
  consumed bone meal changed 744 cells. At Y 319, two natural ticks
  changed leaves at Y 317 and 318 despite a rejected write at Y 320.

The fixture uses brightness 0 or 15, default growth settings and inert
listeners. Java runs `ItemStack.useOn` for bone meal so level reads see
captured changes while direct chunk reads still see the original leaves.
The replay omits queue execution, loot, plugin intervention and player packets.

## Grass, mycelium and leaves

```sh
cargo test --locked --lib play::world::farming::vegetation_comparison::vegetation_spread_snow_and_leaf_updates_match_canvas -- --ignored --exact
```

The [Rust comparison](../../src/play/world/farming/vegetation_comparison.rs)
matched [VegetationTrace.java](VegetationTrace.java) with defaults and again
with grass light checks and leaf decay disabled. Counts below are per run.

- **78 shape updates** call `SnowyBlock.updateShape` for grass, mycelium and
  podzol with both initial snowy values and 13 covers. The flag changed 39 times.
- **208 seeded spread ticks** compare all nine soil blocks and the next
  random long after `SpreadingSnowyBlock.randomTick`. Both runs produced
  56 fades and 20 surface spreads. Disabling light checks added 22 underground spreads.
- **392 leaf states** cover every registered variant. Rust matched placement,
  all 2,352 neighbor scheduling decisions, distance updates and natural decay.
  With defaults, 327 distances changed and 28 leaves decayed, restoring water
  in 14 cases. Disabling decay prevented both distance changes and decay.

Canvas reads a sparse loaded world with brightness 0 or 15. The probe records
one-tick leaf requests and invokes callbacks directly. It omits queue execution,
fluid scheduling, plugin cancellation and loot.

## Sapling growth

```sh
cargo test --locked --lib sapling -- --include-ignored
```

[Live growth](../../src/play/world/farming/saplings/growth.rs) covers oak,
birch, spruce, acacia, dark oak, pale oak, cherry and jungle. A random tick
needs brightness of at least nine above the sapling and a one-in-seven
roll. Eligible bone meal has a 45% chance to advance growth. The first
advance sets stage one. The next attempts a tree. A 2×2 square can mix
stages of the same species. Failed giant growth preserves
all four saplings. A [blocked giant](../../src/play/world/farming/saplings/growth.rs)
captures the restored stages in northwest, northeast, southwest and
southeast order. An attempt that misses the growth roll has no such
capture. [Soil checks](../../src/play/world/farming/saplings/rules.rs)
verify that tree generation leaves bedrock, barriers and portal frames
intact under the pinned permanent block protection setting.

[SaplingTrace.java](SaplingTrace.java) calls the assembled `TreeGrower.growTree`
directly on a flat fixture. Four cherry cases include a dandelion. The
[Rust replay](../../src/play/world/farming/saplings/comparison.rs)
matched all 176 outcomes, 31,064 net block changes and every subsequent
`nextLong`. Cases include fancy oak clipping, stone obstructions, build
height limits and all four trigger corners across chunk boundaries.

| Grower | Cases | Grew | Changed blocks | Podzol |
| --- | ---: | ---: | ---: | ---: |
| Single oak, birch or spruce | 45 | 37 | 3,234 | 0 |
| Acacia | 19 | 16 | 1,344 | 0 |
| Dark oak | 19 | 14 | 2,346 | 0 |
| Pale oak | 14 | 9 | 1,501 | 0 |
| Cherry | 22 | 18 | 5,167 | 0 |
| Cherry with a flower | 4 | 4 | 1,432 | 0 |
| Mega spruce | 8 | 6 | 2,760 | 608 |
| Mega pine | 8 | 6 | 1,712 | 576 |
| Single jungle | 16 | 13 | 851 | 0 |
| Mega jungle | 21 | 17 | 10,717 | 0 |

Acacia cases include all four bend directions, missing forks and clearance
at the edge of the canopy. Dark oak checks include incomplete squares,
hanging branches and both cap outcomes. A vine in the northwest trunk
column suppresses one row of logs. The edge update removes an unattached
vine and retains one attached to a neighboring log. Pale oak also needs
a full square. Its `pale_oak_bonemeal` feature uses the dark oak geometry
and omits the terrain features' moss and creaking heart decorators.

A three-sapling jungle square grows a single tree at the trigger. This
feature ignores vines during clearance and adds none. A complete square
selects mega jungle. A vine blocking the trunk prevents growth and
preserves all four stages. The 17 successful mega jungle cases include
4,211 vine blocks placed by the [trunk and leaf decorators](../../src/play/world/farming/saplings/jungle.rs).
The comparison checks their attachment directions as well as positions.

Cherry cases cover one to three branches, overlapping crowns, hanging
leaves and clipping at the build limit. With a flower in the surrounding
5×3×5 box, oak, birch and cherry have a 5% chance to attempt nest placement.
Three of the four selected cherry seeds produced a nest. The
[native nest test](../../src/play/world/farming/saplings/bees.rs) checks
site order, southward clearance and saved occupants. Site selection uses
the grower's random source. As in `CapturedBlockState.addBees`, the worker's
level stream supplies two or three occupants at commit. Natural ticks use
a separate stream. Bee release and behavior remain unsupported.

Growth requires loaded, writable chunks. A
[save test](../../src/play/world/tests/sapling_save.rs) checks that a write
in progress prevents partial growth and that a birch spanning
four region files survives restart. The direct comparison omits tick
scheduling, bone meal, nest occupants and general neighbor updates.

## Snow layers and ice

```sh
cargo test --locked --lib play::world::farming::snow_comparison::snow_placement_melt_and_ice_formation_match_canvas -- --ignored --exact
```

The [Rust comparison](../../src/play/world/farming/snow_comparison.rs)
matched all 202 cases from [SnowTrace.java](SnowTrace.java).

- **15 supports and 45 placement attempts** exercise `SnowLayerBlock.canSurvive`,
  `BlockPlaceContext` and `BlockItem.getPlacementState`. Eight supports held
  snow and 27 top or side clicks placed a layer.
- **82 random ticks** cover block light 0 and 9 through 12. Snow one to seven
  layers deep melted at light 12 with defaults and stayed intact with snow
  light checks disabled. Ice melted at 11 and 12 in both runs. Eight-layer
  snow was tested only at light 0.
- **60 calls to `ServerLevel.tickPrecipitation`** cover plains and snowy plains,
  wet and dry weather, accumulation caps of 0, 1, 4 and 8, and exposed or
  surrounded water. Snow accumulated 15 times and six water sources froze.

Canvas uses the real biome registry with supplied surface positions, weather
and block light. Rust generates the light with glowstone. The probe omits
column selection, entity collisions and lifting, plugin cancellation and loot.

## Fire placement and spread

```sh
cargo test --locked --lib play::world::farming::fire::comparison::fire_rules_placement_and_spread_match_canvas -- --ignored --exact
```

The [Rust comparison](../../src/play/world/farming/fire/comparison.rs)
matched the assembled Canvas methods called by [FireTrace.java](FireTrace.java).

- **35,723 block states** cover ignition and burn odds, including waterlogging,
  Overworld infinite burning, soul fire support and upper-face sturdiness.
- **512 placement cases** combine 16 supports with all 32 arrangements of
  dry and waterlogged oak slabs above and on the four sides. They compare
  placement, survival, adjacent fuel and shape updates from age-seven fire.
- **256 seeded ticks** call `FireBlock.tick` at a chunk corner. Rust matched
  every scheduled delay, final block change and subsequent `nextInt` value.
  The source aged 15 times and went out 32 times. Another 22 blocks burned
  away and 28 positions caught fire.

The sparse Overworld supplies rain exposure and permission to spread at
normal difficulty. The probe records scheduling requests without running
the queue, neighbor updates, increased burnout or TNT priming.

In the [live fire path](../../src/play/world/farming/fire.rs), a state
change draws a new placement delay before the next spread attempt.
The queue keeps the first request registered for that block.
An [owner check](../../src/play/world/farming/fire/schedule.rs) compares
the next worker draw before and after publication and distinguishes rain
one block east from rain on a diagonal. A
[second check](../../src/play/world/farming/fire/events.rs) burns the
last fuel across a chunk boundary and observes the new flame fade before
the original one.

If a listener cancels a shape fade, the [support sweep](../../src/play/world/farming.rs)
recognizes the fire and its six neighbors by their final state IDs. It
skips that one repeated check. A neighbor change triggers a new check
unless it is reversed before the sweep. This record lasts one active
pass in memory and does not survive a reload.

## Lava ignition

```sh
cargo test --locked --lib -- --include-ignored lava_random_tick lava_resumes_the_upward_walk
```

[Registry format 7](../registry/) adds the lava ignition property.
It differs from a block's burn odds. The
[Rust replay](../../src/play/world/farming/fire/lava_comparison.rs)
checks that property and the spread barrier tag for all 35,723 states.
[LavaTrace.java](LavaTrace.java) runs source and flowing lava on a sparse
level at a chunk corner. For 272 seeded ticks, Rust matched 159 ordered
ignition attempts, 61 vetoes, 71 ordinary and 27 soul fire writes and the
following random draw. These are the writes before placement checks and
neighbor updates. The zero-pass branch computes the state at the fuel
block and writes above it.

A separate [owner test](../../src/play/world/tests/lava_ignition.rs)
selects the source through the live random tick list. It checks speed
zero, the player radius rule, cancellation and a successful cross-chunk
placement with one scheduled fire tick. The Java trace supplies its own
spread permission and event decisions.

## Frost Walker

The [walker](../../src/play/world/farming/frost/walker.rs) tests source water
below a grounded player. It uses fractional player coordinates, a strict
radius, entity occupancy and the block form result on the owning region.
The initial thaw delay ranges from 60 to 120 ticks.

```sh
cargo test --locked --lib -- --include-ignored frost_walker frosted_ice
```

The [sparse Java world](FrostTrace.java) runs the pinned frosted ice block
and collecting neighbor updater. The [comparison](../../src/play/world/farming/thaw/comparison.rs)
checks 128 initial delays, 181 scheduled steps and 12 removals. It compares
239 fade callbacks, 228 block writes, 405 schedule requests and the next
random draws. A separate owner case restores pending thaw work and checks
collapse across a loaded seam with random ticks disabled.
