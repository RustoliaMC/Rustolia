# Vanilla terrain generation

Use the pinned JDK 25 toolchain from the repository root. Keep generated
snapshots under the ignored `target/registry` directory. Rebuild the snapshots
when changing the patched game revision or updating the exporter.

```sh
./gradlew applyAllPatches
./gradlew --quiet --no-configuration-cache -I parity/registry/dump.gradle :canvas-server:rustoliaRegistryDump
./gradlew --quiet --no-configuration-cache -I parity/climate/dump.gradle :canvas-server:rustoliaClimateDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/dump.gradle :canvas-server:rustoliaTerrainDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/ores.gradle :canvas-server:rustoliaOreDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/decorations.gradle :canvas-server:rustoliaDecorationDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/vegetation.gradle :canvas-server:rustoliaVegetationDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/woodlands.gradle :canvas-server:rustoliaWoodlandDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/frost.gradle :canvas-server:rustoliaFrostDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/caverns.gradle :canvas-server:rustoliaCavernDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/structures.gradle :canvas-server:rustoliaStructureDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/temples.gradle :canvas-server:rustoliaTempleDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/templates.gradle :canvas-server:rustoliaTemplateDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/ruins.gradle :canvas-server:rustoliaRuinDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/fossils.gradle :canvas-server:rustoliaFossilDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/aquatic.gradle :canvas-server:rustoliaAquaticDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/stalks.gradle :canvas-server:rustoliaStalkDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/nether_patches.gradle :canvas-server:rustoliaNetherPatchDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/nether_features.gradle :canvas-server:rustoliaNetherFeatureDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/end_features.gradle :canvas-server:rustoliaEndFeatureDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/cities.gradle :canvas-server:rustoliaCityDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/fortresses.gradle :canvas-server:rustoliaFortressDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/bastions.gradle :canvas-server:rustoliaBastionDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/monster_rooms.gradle :canvas-server:rustoliaMonsterRoomDump
./gradlew --quiet --no-configuration-cache -I parity/terrain/nether_population.gradle :canvas-server:rustoliaNetherPopulation
cargo test --locked --lib terrain::
cargo test --locked --test terrain
cargo test --locked --test terrain_parity --test terrain_ores_parity -- --ignored
cargo test --locked --test terrain_structures_parity --test generation_parity -- --ignored
```

The Java source launcher writes `target/registry/terrain.bin` by encoding
vanilla noise parameters, density functions, generator settings, material
rules and conditions, biome climate settings, ordered carvers and the block
tag for protected terrain. The header carries the schema, protocol and game
data versions. A CRC covers the header and JSON payload. Rust resolves
references and compiles the reachable operators before sampling. The codec
subset covers the five pinned vanilla presets, without custom datapacks.

## Rust entry points

- `Terrain::load(VANILLA_TERRAIN)?.sampler(preset, seed)` constructs a
  shareable seeded sampler. Choose `BiomePreset::Overworld`, `LargeBiomes`,
  `Amplified`, `Nether` or `End`.
- `density([x, y, z])` follows Java's scalar interpolation. Use
  `density_column(block_x, block_z)` or `density_chunk(chunk_x, chunk_z)`
  for the volume path. That path mixes Z then X, then takes rounded float
  steps along Y. The End has eight-block-wide, four-block-high cells.
  The other four presets have four-block-wide, eight-block-high cells.
- `base_column` and `base_chunk` resolve positive density, sea level,
  aquifer pressure and fluid post-processing. They return `BaseCell` values.
- `SurfaceSampler::new(sampler, &registry)?` binds block and biome IDs once.
  Its `chunk(cx, cz, &climate_sampler, &biomes)` applies material rules
  including large ore veins, bedrock, surface layers, terracotta bands and
  frozen-ocean and eroded-badlands extensions. Use the same seed and preset
  for both samplers. Supply the local biome sections filled by the
  [climate resolver](../climate/README.md). For custom already-loaded
  neighbors, `chunk_with_quarts` accepts a quart-coordinate callback.
- `carved_chunk` takes the same arguments as `chunk` and includes cave and
  canyon generation from the 17 by 17 source chunk area. `carve` accepts a
  mutable surface result and returns the ordered carving mask intervals.

All block volumes use index `(y - min_y) + height * (local_x + 16 * local_z)`.
The surface result stores runtime state IDs and a parallel array of flags to
mark for fluid post-processing. Those flags do not run fluid ticks. Overworld
generation spans Y -64 through 319. Nether and End generation spans Y 0
through 127, with biome sections and world build height extending to Y 255.

## Dedicated Overworld spawn

Fresh seeded servers check X 40, Z 40 first. The search visits the center
chunk and at most four cardinal neighbors, checking interior columns by
distance within each chunk. It starts at `WORLD_SURFACE_WG` and looks
through up to 16 blocks of dry canopy for a solid, dry floor with two air
blocks above. It rejects nearby hazards. Fallbacks are a single collision-free
snow layer over solid ground, then open water. This bounded search differs
from Canvas's climate-based origin and randomized player spawn radius.

`terrain.spawn` records the chosen block, seed, preset and generation stage.
New players, `/spawn` and default respawns use that location. Returning
players keep their saved position. Older normal previews without this file
retain their original X 40, Z 40 surface. The default `spawn-protection=16`
covers a 33 by 33 block square centered on spawn at all heights. Operators
are exempt. An empty operator list or a nonpositive radius disables protection.

## Ore decoration

`OreDecorator::load(VANILLA_ORES, &registry, preset, seed)?` reads the
independent `target/registry/ores.bin` snapshot. It includes the server's
sorted placement indices, biome filters, rule tests and block tag contents.
The 30 Overworld and 10 Nether placements include stone variants, dirt,
gravel, clay, infested stone and scattered ancient debris. The End has no
eligible ore placements. All three Overworld presets share the same
placement definitions and receive different terrain and biome inputs.

- `decorate(cx, cz, &mut neighbors)` executes the central source once.
  Supply nine `DecorationChunk` values, with rows north to south and each
  row west to east. Its writes may land in any of those chunks.
- `decorate_grid(nw_x, nw_z, width, &mut chunks)` accepts a rectangular
  array in that same order. Coordinates include the one-chunk border.
  Only the interior chunks act as sources. Calling it twice repeats the pass.
- `decorate_target(cx, cz, load)` gets immutable `Arc<CarvedVolume>`
  entries from a caller-owned cache. It replays the nine source chunks
  that can place blocks inside the requested chunk, each with a one-chunk
  halo. This needs a 5×5 grid of pre-decoration volumes. The End only loads
  the target. Cache carved inputs by seed, preset and coordinates. Keep
  previously decorated outputs separate from the input cache.

The target method chooses a fixed local replay order for reproducible
single-chunk generation. A larger batch can produce different results when
earlier sources outside that 5×5 area change later replacement tests or
random draws. The server scheduler's order, Paper custom feature seeds,
non-ore feature writes and dynamic data packs are outside this pass.

## Springs and disks

`TerrainDecorator::load(VANILLA_DECORATIONS, &registry, preset, seed)?`
reads `target/registry/decorations.bin`. This independent stage includes
the same 40 ore placements. It interleaves eight water or lava spring
placements with five disk placements for sand, clay, gravel, grass and
ice patches. Use carved inputs for this stage. Applying it after the
ore-only pass would repeat ore placement.

The input methods match `OreDecorator`. The grid and single-source
methods also report `fluid_ticks` and `post_processing` in Java call
order. `decorate_target` returns a `DecoratedVolume` containing the final
`volume` and both pending update lists restricted to that target.
Positions are absolute block coordinates. A spring requests a zero-delay
tick for the fluid represented by its runtime block state ID. Disks mark
up to two non-air positions above each new run in a column. The terrain
sampler leaves these requests for the host to process.

## Vegetation

`TerrainDecorator::load_vegetation(VANILLA_VEGETATION, &registry, preset, seed)?`
uses the separate `target/registry/vegetation.bin` snapshot (RVEG schema 1).
The 87 Overworld and 17 Nether placements include the mixed stage, 50
surface patch placements and swamp oak trees. Supported patches include
grass, double plants, flowers, dry vegetation, mushrooms and waterside
plants. The implementation samples weighted and noise-based providers
after offset positions pass their predicates. The tree pass includes
trunk clearance, soil, leaves, hanging vines, leaf distances and pruning
of vines that lost support when a new canopy overlapped an older tree.
Block and fluid ticks scheduled later by tree shape updates are outside
this pass. Other tree types and cave and aquatic vegetation remain separate.

## Woodlands

`TerrainDecorator::load_woodlands(VANILLA_WOODLANDS, &registry, preset, seed)?`
uses `target/registry/woodlands.bin` (RVEG schema 2). It includes 13 additional
Overworld feature groups, for 100 Overworld and 17 Nether placements. Trees
include straight and branching oaks, birches and tall birches, spruce, pine
and fallen logs. The selector keeps Java's child placement filters,
including snow scans in groves. Decorations include leaf litter, stump vines,
mushrooms and occupied bee nests. Exposed tree faces also remove orphaned
halves of tall plants. Giant conifers, tropical trees, dark oak and cherry
are among the unsupported families.

`decorate_woodland_target` returns the decorated volume and the target's
generated nests. `GeneratedNest::to_nbt` serializes the block entity and its
occupants. Single-source and grid methods also expose `DecorationReport::nests`.
`Generator::with_woodlands` persists them alongside the matching nest blocks.
Bee behavior is a separate step.

## Frost

`TerrainDecorator::load_frost(VANILLA_FROST, &registry, preset, seed)?`
uses `target/registry/frost.bin` (RVEG schema 3). This profile adds the two
iceberg placements, blue ice, packed ice spikes and the surface freeze
pass to woodlands, for 105 Overworld and 17 Nether placements. Height
adjustments and frozen-ocean noise determine the local temperature.
The freeze pass runs against generation-time brightness, before lighting.
It converts surface water to ice, places snow layers and updates snowy
soil states. The sampler uses static support metadata for generated blocks.
Other collision contexts and changes due to weather after generation are
outside this stage.

`Generator::with_frost` selects this profile.

## Caverns

`TerrainDecorator::load_caverns(VANILLA_CAVERNS, &registry, preset, seed)?`
uses `target/registry/caverns.bin` (RVEG schema 4). It adds surface and
underground lava lakes and amethyst geodes to the frost stage. These 108
Overworld and 17 Nether placements include Java's cavity and barrier
checks, ordered post-processing requests, cracked and intact geode shells,
amethyst buds and clusters. `GeneratedBlockTick` carries the namespaced
block ID, absolute position, delay and priority for scheduled block updates.
Lava lake air ticks and fluid ticks from geode cracks persist in independent
Anvil queues. Future execution of these ticks is a separate step.

`Generator::with_caverns` selects this profile.

## Structure placement and buried treasure

`terrain::structure::StructureCatalog::load(VANILLA_STRUCTURES, &registry)?`
reads `target/registry/structures.bin` (RSTR schema 2). The Java exporter
loads vanilla world registries and biome tags and applies Canvas's default
Spigot world seeds. It records the dimension's eligible structure sets,
generation step indices, original registry salts and spawn targets.

- `catalog.plan(&climate, preset, seed)` selects 18 Overworld, three
  Nether or one End set. Use `plan_with` and `StructureSeeds` for
  per-world placement, mineshaft, buried treasure and stronghold overrides.
- `spawn_target()` and `origin()` expose the terrain noise search and
  corresponding chunk. They do not choose a safe player spawn height.
- `potential_chunk(set_id, chunk)` finds the random-spread position.
  `is_candidate` checks frequency reductions and exclusion zones too.
  `ring_positions("minecraft:strongholds")` computes and caches biome-
  relocated ring positions. `candidates(chunk)` returns ordered sets and
  weighted retries. Each attempt still requires its own generation checks.
- `buried_treasure_start(&terrain_sampler, chunk)?` applies placement
  and biome checks at the noise-based ocean floor. Its `place` method
  searches the partially decorated terrain, fills exposed sides and
  chooses a chest orientation and loot seed. A failed substrate search
  preserves the original start box without placing a chest.

`Generator::with_treasure` combines caverns with the underground structure
pass. This is the default for `generate` and new `terrain` previews. Existing
previews retain their original seed and generation stage. After the base
registry, `generation::LATEST_INPUTS` lists the required snapshots and
export commands. Only buried treasure produces pieces in this profile.
The Anvil file retains starts, references, piece bounds and deferred loot
table metadata. Live [buried treasure](../loot/#generated-chest-loot) fills the
inventory when first opened, broken or read by an active comparator.

## Initial animal groups

New dedicated Overworld chunks use the pinned CREATURE weights and group
sizes for cows, pigs, chickens and sheep. The [registry comparison](CreatureTables.java)
covers all 56 Overworld biomes and 171 ordered entries, including unsupported
species. The Rust loader selects the group using the zoomed biome and the
probability using the local noise biome. It resolves neighboring biome cells
and placement before dispatch to the region owner. The owner checks
`spawn_mobs` and publishes one population pass per generated chunk.

```sh
cargo test --locked --lib creature_tables_match_canvas -- --ignored
```

In a seed-zero dedicated trial, views centered at (-44.5, 73, 21.5),
(40, 74, 40) and (-23.5, 110, -55.5) produced four chickens, four pigs,
eight cows and ten sheep. All 26 UUIDs survived reload. A separate run
disabled spawning for the first two views. Enabling it later affected only
new chunks. These are Rust integration observations. Other animals, baby
variants, full placement comparisons, lighting contributions from adjacent
chunks and ongoing natural spawning remain open.

## Swamp huts

`Generator::with_swamp_huts` adds swamp huts to the treasure profile
using the same snapshots. A fresh dedicated Overworld also generates
[monster rooms](#monster-rooms). The following selection applies to normal,
amplified and large biomes.

| Fresh world | Stage in `terrain.seed` | Additions to cavern terrain |
| --- | --- | --- |
| Dedicated, `generate-structures=true` | `swamp_huts_and_rooms` | Buried treasure, swamp huts and monster rooms |
| Dedicated, `generate-structures=false` | `caverns_and_rooms` | Monster rooms |
| `terrain` preview | `treasure` | Buried treasure |

Both launchers resume the saved stage and seed, even after a change to
`generate-structures`. Existing `swamp_huts` and `caverns` worlds keep their
original placements when generating new chunks.

At the lower level, `plan.swamp_hut_start(&terrain_sampler, chunk)?` selects the
orientation and checks the biome at the unmodified world surface. Its
`place` method averages the motion-blocking heights without leaves across
the footprint. It builds the hut, rotates and mirrors the roof stairs,
extends supports through water and plants, and queues fence shape checks.

Each successful piece records the witch and cat spawn requests in
`rustolia:pending_structure_spawns`, using an entity ID and the absolute
block coordinate. `StructureSpawn::position()` centers X and Z. On load,
[`ChunkData::hut_spawns`](../../src/chunk/spawns.rs) checks the generation
stage, the local `minecraft:swamp_hut` start and its packed reference. It
checks the two requests against the `minecraft:tesh` piece's spawn flags,
orientation, ground height and bounds. The live server tracks consumption
separately in `rustolia.mobs.dat` in the world directory, so reloading can
preserve the original Anvil requests without spawning duplicates.

For a reproducible example, start a fresh normal Overworld with
`level-seed=0` and structures enabled. Chunk (-3981, -4058) contains a hut
with both spawn positions at (-63690.5, 65, -64925.5). The live path covers
movement and basic steering. Full mob AI, loot and stock-client behavior
remain unverified.

## Jungle temples and desert pyramids

`Generator::with_temples` extends the swamp hut profile. The optional
`target/registry/temples.bin` (RTMP schema 1) records the local geometry
from compiled Java pieces and their rotated state palettes. Dynamic
material choices, supports and container markers stay symbolic. Rust
checks the four noise-column corners and center biome, places blocks,
and runs the structure, world-region and positional random sources.
It retains deferred loot for chests, dispensers and suspicious sand.

- `plan.temple_start(&sampler, chunk, TempleKind::Jungle)?` checks one
  jungle temple site. Use `TempleKind::Desert` for a desert pyramid.
- `start.place(&catalog, &registry, &mut chunks)?` takes one jungle
  chunk or four desert chunks from northwest to southeast. Load the
  geometry with `TempleCatalog::load(VANILLA_TEMPLES, &registry)?`.
  Each returned slice carries a placement result, start tag and the
  destination's generated block entities.
- For an integrated feature pass, attach the geometry to the structure
  catalog using `with_temples`, then call `decorate_structure_target`
  with `StructureProfile::Temples`. This writes an origin start and
  references in each intersecting chunk. The target-only sampler chooses
  the pyramid base once from the entire carved 21×21 footprint with
  the northwest chunk's offset. This keeps neighboring targets consistent.

Another source order or changes to the ground before structure placement
can affect the base height in a running server. The world-region random
stream starts from its seeded state for the destination chunk. Prior
consumption by unsupported features, container activation, redstone,
archaeology interactions and Bukkit events remain outside this pass.

## Igloos and shipwrecks

`Generator::with_templates` extends the optional temple profile. Run
`rustoliaTemplateDump` to create `target/registry/templates.bin` (RTPL
schema 1). The Java exporter loads the supplied vanilla resources through
`StructureTemplateManager`, saves their updated NBT and records the
ordered selection lists, rotated block IDs, waterlogged variants and
normalized block entity tags. The local snapshot contains three igloo
pieces and 20 shipwrecks. Keep it in the ignored registry directory.

- Attach `TemplateCatalog::load(VANILLA_TEMPLATES, &registry)?` to the
  structure catalog using `with_templates`. For the integrated profile
  attach the temple catalog too, then use `StructureProfile::Templates`.
- `plan.igloo_start(&terrain_sampler, chunk)?` chooses the rotation and
  basement depth. `plan.shipwreck_start(&terrain_sampler, chunk)?` tests
  weighted ocean and beached attempts using their respective heightmaps.
- `start.place(&registry, read)?` takes a function from absolute block
  positions to runtime state IDs. Provide the source plus all eight
  neighbors. The returned slices contain final writes, block entities,
  ordered water updates and references for the affected chunks.
- Rust transforms each piece around its pivot, recomputes the igloo
  entrance elevation per destination and selects the shipwreck elevation
  once across the unrotated footprint. It resolves the positional wood
  palette, fills waterlogged blocks, updates stair, fence, bar and door
  shapes and draws the original chest and marker seeds.
- Each igloo laboratory queues its two inhabitants under
  `rustolia:pending_structure_spawns` with the block coordinate, transformed
  position, template NBT and rotation for future mob construction. Their
  original UUIDs are removed. No live entities are spawned in this pass.

Placement replays complete starts in row order against carved terrain
before merging writes into each destination at its structure step. Other
decoration orders, overlaps with other structures and plugin changes can
alter the Java result. The shape pass updates the template and records
water ticks inside its chunk bounds. A general neighbor-update engine,
tick execution, interaction with deferred containers, custom templates
and Bukkit transformations remain separate work.

## Ocean ruins

`Generator::with_ruins` adds warm and cold ocean ruins to the template
profile. The optional `target/registry/ruins.bin` file (RRUI schema 1)
contains 48 templates, Java's ordered selection lists and the two
probabilities governing the main building and surrounding cluster. This
snapshot is independent of `templates.bin`. The older profiles and defaults
keep their own markers and existing snapshot requirements.

- Attach `RuinCatalog::load(VANILLA_RUINS, &registry)?` using
  `StructureCatalog::with_ruins`, then call
  `plan.ocean_ruin_start(&terrain_sampler, chunk)?` for individual starts.
  `start.chunk_bounds()` returns the inclusive northwest and southeast
  corners of the reference area. Some cluster references lie between
  buildings and have no writes.
- The generator rolls the size and layout, including the parent exclusion
  box, then places one layer per warm building or three per cold building.
  Each clipped piece recalculates the ocean floor and sinks on steep slopes.
  Per-position integrity checks run before a shuffle of all surviving
  non-marker blocks in the piece. Up to five eligible sand or gravel blocks
  per pass get a deferred archaeology table and positional loot seed.
- The integrated `StructureProfile::Ruins` uses the existing 5×5 carved grid
  plus any additional volumes needed by nearby clusters. Individual starts
  can reach three chunks northwest and one southeast. Exposed faces and
  neighboring feature sources can require terrain up to five chunks from
  the target. Additional volumes are loaded once per replay.
- The profile records chest loot, drowned spawn requests, water updates
  and scheduled block ticks for falling material and bubble columns.
  Drowned creation, loot unpacking, brushing, ticking and live entity
  behavior remain pending. As for igloos and shipwrecks, surrounding terrain
  and a different placement order can change a running server's result.

## Nether fossils

`Generator::with_fossils` enables Nether fossils and dried ghasts. This
optional profile uses the registry, climate, terrain, cavern and structure
snapshots plus `target/registry/fossils.bin` (RFOS schema 1) in the Nether.
The exporter reads all 14 bone templates and the four dried ghast rotations.
Other dimensions keep the ocean ruin profile. Existing stages and their
snapshot requirements are unchanged.

- Attach `FossilCatalog::load(VANILLA_FOSSILS, &registry)?` with
  `StructureCatalog::with_fossils`. Use
  `plan.nether_fossil_start(&terrain_sampler, source)?` to check a single
  source. It samples a random column and height, searches down to the
  surface of a cavity above sea level and tests the biome at that height.
- `plan.nether_fossils_in_chunk(&terrain_sampler, chunk)?` includes the
  12-block reference margin and returns starts in Java's reference set
  order. `plan.fossil_beardifier(&terrain_sampler, chunk)?` combines their
  rigid BEARD_THIN contributions. `beard.density_chunk(&terrain_sampler,
  chunk)` returns adjusted density before block selection.
- For custom decoration, use `carved_chunk_with_beardifier` for every
  terrain input, then `StructureProfile::Fossils`. The integrated generator
  does this before material replacement and carving. The raw
  `Generator::generate_density` preview keeps its empty structure context.
  Changing from the fossil profile to an earlier Nether stage or back
  invalidates the carved volume cache.
- The structure step rotates the bones and chooses a potential dried ghast
  position with the piece's positional random stream. Repeated writes of
  one fossil are combined into a single set of destination slices. Live
  neighbor updates and hydration are outside this pass.

## Aquatic plants and coral

`TerrainDecorator::load_aquatic(VANILLA_AQUATIC, &registry, preset, seed)?`
uses `target/registry/aquatic.bin` (RVEG schema 5). This optional feature
profile extends caverns to 120 Overworld and 17 Nether placements. The
exporter loads the world registries with bound vanilla tags so coral
providers can select the same ordered blocks as the server. Rebuild it
after changes to block state IDs or tags.

- Seagrass and sea pickles test the ocean floor and biome at each
  triangular patch offset. Tall seagrass checks both fluid volumes,
  including the distinction between full falling water and a source.
- Kelp and coral densities use vanilla biome simplex noise. Each kelp
  column checks two water blocks ahead, preserving the randomized tip
  when space runs out. Warm oceans choose between five coral colors and
  three shapes. Trees, claws and hollow cuboids apply their top and wall
  decorations immediately, so subsequent branches see the earlier changes.
- `Generator::with_aquatic()` combines these features with the optional
  fossil structure profile. Use its structure files and `aquatic.bin` in
  place of `caverns.bin`. The default generator and older profiles keep
  their previous snapshot requirements.
- The feature pass uses static generation-time support checks. Coral
  drying, fluid propagation, plant growth and later neighbor updates
  remain separate work.

## Sugar cane, cactus and bamboo

`TerrainDecorator::load_stalks(VANILLA_STALKS, &registry, preset, seed)?`
uses `target/registry/stalks.bin` (RVEG schema 6). This profile includes
the aquatic placements and adds four sugar cane, two cactus and two
bamboo placements, for a total of 128 Overworld and 17 Nether placements.
`Generator::with_stalks()` combines it with the optional structure stages.
Use this snapshot instead of `aquatic.bin` for that generator.

- Sugar cane requires both a valid substrate and neighboring water. The
  placement filter accepts source and flowing water.
- Cactus tests each side for solid blocks and lava, then checks the
  liquid state above. The biased height draw precedes the flower draw.
  Cactus and sugar cane both shorten their columns when the probe one
  block above the next write encounters an obstacle.
- Bamboo uses its own soil and podzol tags, optional circular podzol
  patches, varying trunk height and three terminal leaf states. Later
  plant growth, breaking and damage behavior are separate from generation.

## Nether deposits and plants

`TerrainDecorator::load_nether_patches(VANILLA_NETHER_PATCHES, &registry, preset, seed)?`
uses `target/registry/nether_patches.bin` (RVEG schema 7). It keeps the 128
Overworld placements in the stalk profile and extends the Nether from
17 to 29 placements. `Generator::with_nether_patches()` uses this file with
the optional structure stages, including Nether fossils. Existing preview
markers continue to use their original snapshots.

- Basalt and blackstone blobs search downward for netherrack, then use
  independently drawn radii with a Manhattan distance limit.
- Both glowstone placements require an overhead support. Each accepted
  origin tries 1,500 offsets, extending only into air with exactly one
  adjacent glowstone block.
- Ordinary and soul fire, mushrooms, crimson roots, warped and crimson
  vegetation and Nether sprouts use biome and support checks. Forest
  patches collect all candidate cave floors before the first offset draw.
  A rejected biome or substrate can still count as a floor for this search.
- This profile reads 128-layer carved inputs with 16 biome sections and
  expands the working columns to all 256 build layers. This permits
  mushrooms above the bedrock roof and keeps high fossil blocks visible
  to subsequent features. Height-range modifiers still sample the original
  128-layer interval. Subsequent calls on overlapping windows also accept
  columns already expanded by this pass.

## Nether formations and fungi

`TerrainDecorator::load_nether_features(VANILLA_NETHER_FEATURES, &registry, preset, seed)?`
reads `target/registry/nether_features.bin` (RVEG schema 8). The cumulative
snapshot contains all 37 placements in the pinned Nether biome feature lists
and the same 128 Overworld placements. `Generator::with_nether_features()`
also includes the existing optional structure stages. Older profiles and
the default preview keep their original behavior.

- Lava deltas visit sites by Manhattan distance so earlier rim and lava
  writes can affect later checks. Both sizes of basalt column cluster use
  weighted reach and count selection, the Nether sea level at Y 32 and
  a block tag for forbidden supports. Hanging basalt pillars descend from
  ceilings and project their bases onto the terrain.
- Crimson and warped huge fungi check the matching nylium and the 128-layer
  generation depth. Crimson caps can grow hanging vines. Separate weeping
  vine patches spread wart blocks from the ceiling. Twisting vines search
  downward for a floor and grow upward. Both vine patches preserve the tip
  when truncating a column and sample a block age only for a surviving tip.

The feature list excludes structures and later simulation such as growth,
fire spread and damage. The Java test launcher supplies the generator for
height predicates through a mock chunk source.

## End placements

`TerrainDecorator::load_end_features(VANILLA_END_FEATURES, &registry, preset, seed)?`
reads `target/registry/end_features.bin` (RVEG schema 9).
`Generator::with_end_features()` keeps the 128 Overworld and 37 Nether
placements and adds all five placements in the pinned End biome lists.
Older snapshots and the preview default remain available.

- Small End islands use a rarity draw, a weighted one-or-two count and
  shrinking layers of End stone. Chorus plants use the motion-blocking
  heightmap, the exported support tag and recursive branches. Growth
  recomputes each affected stem's six connections. This profile expands
  End columns to 256 layers so tall plants can cross Y 127.
- The spawn platform crosses a chunk boundary. Its obsidian floor is at
  Y 48 with three cleared layers above it. Return gateways have a bedrock
  frame and a block entity with exact exit coordinates `[100, 50, 0]`.
- The seed determines the ten spike heights, radii and two iron-bar cages
  through a legacy random stream. Each spike's crystal yaw comes from its
  own feature stream. The chunk stores fire and bedrock, plus a deferred
  crystal request in `rustolia:pending_structure_spawns`. The request
  includes the absolute block position, yaw and dragon-fight flag.

Entity creation, dragon battles, gateway transit and runtime chorus growth
remain separate work.

## End cities

`Generator::with_end_cities()` adds End city starts and references to
`with_end_features()`. In the End this requires `structures.bin` and
`target/registry/cities.bin` (RCIT schema 1) alongside the RVEG 9 snapshot.
The generator marks these chunks with `rustolia:terrain = end_cities`.
Other dimensions retain the previous profile. The preview default is unchanged.

- Attach `CityCatalog::load(VANILLA_CITIES, &registry)?` with
  `StructureCatalog::with_end_cities`. Use
  `plan.end_city_start(&terrain_sampler, source)?` to check the spread
  position, biome and minimum height of the four rotated samples.
  A seeded legacy random stream chooses the rotation, towers, bridges,
  houses and optional ship. Recursive branches use the first intersecting
  piece to decide whether the entire branch fits.
- The catalog includes 19 templates, rotated states, block entity data
  and the support states needed by wall banners. `TemplateStart::place`
  resolves all intersecting destination chunks within the eight-chunk
  reference radius. Its reader must supply the surrounding blocks for
  shape updates. The integrated generator uses a 5×5 input grid and
  replays the inner nine source chunks in decoration order.
- Only the origin saves the start. Intersecting chunks save references,
  including chunks in another Anvil region. Chests store loot tables and
  seeds. Shulkers and elytra frames are deferred requests under
  `rustolia:pending_structure_spawns`. The frame includes its item and
  horizontal direction. Live entity creation and loot opening are separate.

## Nether fortresses

`Generator::with_fortresses()` adds Nether fortresses to the preceding
profile. It uses `target/registry/fortresses.bin` (RFRT schema 1) alongside
the structure, fossil and RVEG 9 catalogs in the Nether. The End keeps
cities and all other dimensions retain the preceding profile.

- Attach `FortressCatalog::load(VANILLA_FORTRESSES, &registry)?` with
  `StructureCatalog::with_fortresses`. Call
  `plan.fortress_start(&terrain_sampler, source)?` to check the Nether
  complexes placement and weighted choice. If a bastion is tried first,
  the center of its rotated starting piece determines biome eligibility.
  Rejection permits a fortress attempt. Accepted bastions reserve the site.
  The next profile builds those bastions.
- Each start has independent bridge and castle weights, piece limits and
  pending children. The layout uses the seeded selection order, collision
  checks, end filler seeds and final vertical adjustment. The exporter
  captures 13 fixed piece geometries. Rust generates the fourteenth piece,
  the irregular bridge end, from its own random stream.
- `FortressStart::place_chunk` resolves one destination against existing
  terrain. The reader must include adjacent blocks for chest orientation.
  The integrated generator places fortresses before fossils at decoration
  step 7. It stores references within eight chunks, fills support columns,
  queues fence updates and lava ticks, and saves the completed start's
  chest and spawner flags at the origin. Chests retain their loot table and
  seed. Blaze spawners retain their entity configuration and initial delay.
  Live spawning, structure-specific monster populations, fluid simulation
  and loot opening are separate work.
- From this profile onward, each source chunk intersecting a fossil piece
  places the entire rotated skeleton, including bones across chunk boundaries.
  The 12-block reference margin alone cannot trigger placement. Rust updates
  exposed bastion walls and checks the dried ghast position against the
  blocks present at this point in decoration. A bone may also stop a later
  chunk's fortress support column. Earlier profiles retain their original
  fossil-only placement behavior.

## Bastion remnants

`Generator::with_bastions()` adds the second entry of the weighted Nether
complexes set. The Nether uses `target/registry/bastions.bin` (RBST schema 1)
alongside the fortress, fossil, structure and RVEG 9 catalogs. Other presets
keep their previous behavior. The default preview stage is unchanged.

- Load `BastionCatalog::load(VANILLA_BASTIONS, &registry)?` with
  `StructureCatalog::with_bastions`. The snapshot contains 61 pools including
  the empty fallback, 176 weighted entries, 167 single-palette templates,
  637 connectors, state rotations and 13 processor lists. It contains no
  sampled world layouts or placement results.
- `plan.bastion_start(&terrain_sampler, source)?` checks the weighted choice
  and the biome at the rotated center. Rust grows the jigsaw graph with
  shuffled weighted pools and connectors, facing and joint checks, separate
  interior collision spaces, a depth limit of six and paired junctions.
  This implementation supports the pinned rigid single-template pools with
  zero placement and selection priorities. Terrain-matching pieces, aliases,
  nonempty fallback pools and other jigsaw structures require further work.
- `BastionStart::place_chunk` applies the block and height-dependent
  degradation rules from a random stream seeded at each block. The integrated
  generator places bastions at step 4 before fortresses and fossils. Only the
  source saves the start. Other destinations store references, including
  those across region boundaries. Chests retain their table and loot seed.
  The treasure room spawner retains its magma cube configuration. Piglins,
  brutes and hoglins remain deferred under `rustolia:pending_structure_spawns`.
  Live entity creation, loot opening and spawner ticks are separate work.

## Monster rooms

The [dedicated launcher](../../scripts/start-rustolia.sh) prepares
`target/registry/monster_rooms.bin` (RVEG schema 10). Both dedicated
[stages](#swamp-huts) retain the 108 cavern placements and add the two
dungeon placements. They preserve the global feature indices and omit
the snapshot's 20 additional aquatic and stalk placements. Canvas runs
these dungeons as biome features even when structure generation is off.

`Generator::with_monster_rooms()` adds the ordinary and deep Overworld
dungeons to the cumulative bastion profile. This optional `monster_rooms`
stage uses the full snapshot in place of `end_features.bin`, with the same
structure catalogs as the bastion profile for that dimension. It includes
130 Overworld, 37 Nether and five End placements.

- `TerrainDecorator::load_monster_rooms(VANILLA_MONSTER_ROOMS, &registry, preset, seed)?`
  includes both placements at the underground structures step. They use
  separate random streams and biome filters. The first attempts ten sites
  between Y 0 and 319. The second attempts four between Y -58 and -1.
- Each site needs a solid floor and ceiling and one to five two-block-high
  openings. Placement checks the block below each wall cell before writing
  cobblestone or clearing the cell. Floor draws for mossy cobblestone
  precede the protected block check. Chests require exactly one solid
  neighbor and use the separate solid-render test to choose their facing.
- `DecorationReport::room_entities` includes chest and spawner tags for all
  affected chunks. `DecoratedVolume::room_entities` and the integrated Anvil
  writer keep only the destination's records. A room can cross two chunk
  boundaries. It is a placed feature and adds no structure start or reference.
- A generated single chest stores the `minecraft:chests/simple_dungeon`
  table and seed. The first successful open, active comparator read or
  accepted break rolls the [dungeon loot](../loot/#dungeon-chests).
  A spectator cannot trigger a fill by opening the chest. Copied worlds,
  modified records, custom tables, plugin loot edits and automatic refills
  remain outside this path.
- The generation worker has no ticking region, so new room spawners use
  vanilla defaults and save all six settings explicitly. Later changes to
  `blocks.spawner` integer settings leave those values intact. The initial
  delay is 20 ticks and the mob is a skeleton, zombie or spider.
- [Chunk delivery](../../src/chunk_wire/entities.rs) and
  [egg updates](../../src/play/world/mobs/spawner/packets.rs) rebuild
  display tags for supported spawners. They include the current delay,
  Paper's extended delays when needed and the supported entity ID when
  assigned. They omit `SpawnPotentials`, components and private data. For
  records outside the editable format, only fresh room defaults with one
  of the three original mob IDs qualify for the limited display fallback.
  See [live spawner checks](../play/#mob-spawners) for countdowns, spawned
  mobs and restart observations. Nether blaze and magma cube spawners
  remain outside the live simulation.

## Differential coverage

The ignored test invokes Java's compiled `RandomState`, `NoiseChunk`,
`MaterialSystem`, `WorldCarver` and the generator's mask application against
temporary `ProtoChunk` objects. It uses seeds 0, -123456789 and the largest
signed 64-bit seed with five presets at the origin, a negative chunk and a
world-border chunk. The comparison covers 1,950 scalar float bit patterns,
11,520 column checksums over 3,244,032 density samples, every corresponding
base block and fluid flag, and column checksums of all states and flags
both after surface replacement and after carving. It separately checks all
45 ordered mask checksums. Climate-based resolution is used at the origin.
Other non-End chunks use alternating test biomes to exercise more material
conditions. An additional 1,533 End positions check erosion bits, raw biome
lookups and all 16 sections, including both sides of the main island boundary.

The separate ore test invokes the compiled `FeatureSorter`, `FeaturePlacer`,
`OreFeature` and `ScatteredOreFeature` against synthetic layered chunks with
water, air pockets, tuff and biome boundaries. The test runs all nine
overlapping sources in each of nine grids across three dimensions and three
seeds. It compares eligible and successful placements, Java random draw
counts and 729 whole-volume checksums after successive writes. It also
checks that target replay reproduces the center of the same grid.
The test repeats the grid comparison for mixed placements, adding shallow
water, mud, snow and cave layers. It checks 729 more volume checksums plus
the full ordered lists of spring ticks and disk post-processing calls.
The vegetation stage adds 15 grids, including three overlapping swamp
forests, meadow, flower forest and jungle cases. Woodlands adds 27 grids,
including forced meadow nest seeds, forest, birch forest, taiga, snowy
grove and river cases. Tests compare the full serialized nest tags with
`BeehiveBlockEntity.saveWithFullMetadata`. Frost adds 21 grids, with
forced round and elliptical icebergs, cold ocean, ice spike, snowy
forest and high-altitude cases. Caverns adds 17 grids, including dry and
submerged geodes, underground lakes and cross-chunk surface lakes.
Together the six profiles cover 882 sources and 7,938 full-volume
checksums. Each profile reruns the
target-only API against the center of each ordered replay.

The structure comparison checks seven seeded plans, 182,272 random-spread
positions with acceptance and locate coordinates, 256 relocated strongholds
and a Java replay of 96 weighted retry orders. Thirty candidate chunks
exercise actual Java buried treasure generation. Twelve valid starts each
run six controlled terrain variants through `BuriedTreasurePiece.postProcess`.
The fixture replaces the live Bukkit chest adapter with a real
`ChestBlockEntity`, preserving Java reorientation, loot seed draws and NBT
serialization. Rust matches block checksums, start tags, packed chunk
structure data and chest tags. A separate Anvil round-trip checks the
seed 0 chest at (-1719, 61, -951) and replay of its older caverns profile.

Twelve Java swamp hut starts cover all four orientations and three seeds.
Each runs against flooded, sloping and ceiling-clipped terrain, comparing
36 complete chunk checksums, start and piece NBT, the transformed spawn
coordinate and ordered fence updates. The fixture marks the two mob flags
on the reloaded Java piece to skip live entity construction. An Anvil
round-trip checks the two pending requests at (-63691, 65, -64926).

The temple comparison invokes Java's original piece geometry separately
from the exporter. It checks 24 starts, 180 clipped chunk results and
542 block entity tags across flat, sloping and ceiling-clipped terrain.
The checks cover RNG counts, chest and dispenser loot seeds, suspicious
sand selection and changing start metadata. As for buried treasure, the
Java fixture substitutes the live Bukkit container adapters. The Anvil
test requests a pyramid's southeast reference before its northwest
start and checks all four chunks after reopening the region.

The template fixture exercises 47 sites across three seeds, including
all 20 ocean and 11 beached choices and all four igloo rotations with
and without basements. Flat, sloping and submerged terrain yield 141
starts and 429 destination checksums. Tests compare Java's initial and
final start NBT, draw counts, 324 block entity records, 22,797 ordered
water tick positions and 48 transformed spawn requests. Java runs its
original shape, waterlogging and loot code with a controlled terrain
view. The fixture uses Java's template entity transforms without live
mob creation. The Anvil test generates neighboring destinations before
their igloo and shipwreck starts, then reopens both regions.

The ocean ruin oracle uses actual `OceanRuinPiece.postProcess`,
`BlockRotProcessor`, `CappedProcessor` and loot processors. A test double
provides the world seed to the cap, and the fixture replaces live Bukkit
chest placement and mob construction. It compares 32 sites in three
terrain variants, 420 destination checksums, 1,778 block entity records,
405 drowned spawn requests, 11,106 ordered water updates and 18,236
ordered block ticks. The Anvil test covers a warm ruin and a cold cluster
whose outlying building is generated before the start two chunks away.

The Nether fossil oracle checks 384 candidate chunks across three seeds,
including 54 valid starts. It compares raw floating-point checksums of
the Java beard adjustment and final density, followed by base block
checksums for 14 isolated starts and 42 destination chunks with up to
three references. The Java placement checks 28 empty or solid terrain
cases, 186 chunk checksums, start NBT and six dried ghasts. The Anvil
test reloads a fossil crossing a chunk edge, a shared reference chunk,
terrain altered outside the bone footprint and a dried ghast. Switching
back to the older cavern profile restores its original output.

The aquatic comparison replays all nine overlapping feature sources
in each of 21 grids and checks 1,701 destination checksums. It covers
all twelve added placements, including sloping sand and magma beds,
flowing water, shallow columns and river and swamp biomes. The Anvil
test reopens a coral reef, a deep ocean kelp bed and a river with both
types of seagrass, then checks that the older stage remains reproducible.

The stalk comparison covers all eight added placements in another 21
grids, including banks with flowing water, neighboring lava and overhead
obstructions. It checks 1,701 destination checksums and source draw counts.
The Anvil test reopens natural swamp, desert and bamboo jungle chunks and
checks the sugar cane column, cactus flower, bamboo age and leaf states,
and podzol.

The Nether patch comparison covers 24 grids with nine overlapping sources
each, including 18 Nether grids across the five biomes. Java and Rust compare
1,944 destination checksums, source draw counts and scheduled updates. All
12 additional placement groups succeed at least once, for 448 successful
source placements. The fixtures include mushroom growth positions at Y 128.
The Anvil test checks five natural chunks including glowstone, both fires,
fungi, roots, sprouts, a mushroom and both replacement materials. It
switches back to the stalk profile and checks the earlier chunk's full NBT.

The Nether formation comparison repeats these 24 grids with all 37 Nether
placements enabled. The eight additional groups have 235 successful source
placements. Java and Rust compare 1,944 more destination checksums, draw
counts and scheduled updates. Three natural chunks round-trip through Anvil
with lava, magma, basalt, both stem and wart types, shroomlight and both
vine plants and tips. Returning to the patch profile reproduces the
original forest chunk's NBT.

The End comparison uses 18 grids including the central island, outer biomes,
an elevated surface near the world border and a mixture of all five biomes.
It checks 162 source draw counts, 1,458 destination checksums, four gateway
block entities serialized by Canvas and 17 crystal positions and yaw values.
The Java launcher uses in-memory chunks. It intercepts crystal creation
and Bukkit's block batch so the feature implementations run without a live
server. Seven generated chunks round-trip through Anvil, covering both
halves of the platform, an island, a gateway with chorus plants, a guarded
spike and the same spike position at two seeds. Restoring the previous
profile reproduces the original highlands chunk's full NBT.

The city oracle checks 87 spread candidates across three seeds, including
79 rejections. Seven city layouts exercise 144 destination chunks on
seeded End noise terrain. The comparison covers start NBT, full 256-layer
block checksums, random draw counts, 128 block entity payloads and 129
shulker or item frame requests. The Java launcher uses the original
template processors and chest markers. It records spawn requests in place
of creating entities in a live level.

A second comparison checks eight populated chunks across the same three
seeds. Canvas runs the city pieces and ordinary End features in the same
nine-source order. Rust writes and reloads each chunk through Anvil before
comparing its full block checksum. The seed-zero city at `(287, -257)`
spans four region files. Other cases include a ship with two seeded
treasure chests, a dragon head and an elytra frame, and a tower reaching
Y 152. Restoring `with_end_features()` recovers the previous origin NBT.
These windows each contain a single city start. Interactions between
overlapping starts and other source scheduling orders remain unverified.

The fortress comparison covers 96 Nether complex candidates across three
seeds. Canvas selects 33 fortresses directly, 13 after rejecting a bastion
and 50 bastions. The 46 fortress start tags cover 5,596 pieces across all
14 types and four orientations. Three starts also run placement on seeded
Nether noise terrain. The test compares 477 full-height chunk checksums,
per-chunk random draw counts, 4,903 fence updates, six lava tick calls,
19 chest tags, six blaze spawner tags and the final start tags. The Java
oracle replaces the live Bukkit adapters for chests and spawners with
in-memory block entities.

Seven naturally decorated chunks from seed zero round-trip through four
Anvil regions around the fortress at `(-126, -251)`. They include a
reference-only corner, a spawner chunk with two fossil references and
two chests in different regions. Both lava tick calls for the entrance
produce one stored tick. Restoring the previous profile reproduces the
original chunk NBT. The Java checksum comparison isolates fortress
placement from other features.

A separate comparison checks four seed-zero chunks with two fortress
references apiece. The starts at `(-375, -1062)` and `(-369, -1052)` share
three of the chunks. At `(1293, -1855)`, two other fortresses write to
some of the same blocks. The Java oracle places both starts in reference
order on seeded Nether noise. Rust runs its normal multi-reference pass
with ordinary biome features disabled in the input grid. Structure selection
still uses the seeded Nether biome resolver. The test compares all 262,144
block state IDs, reference order, random draw counts and 156 fence updates.
These chunks contain no chest or spawner markers.

The bastion comparison covers all 63 bastion-first attempts from the same
three seeds. It checks 13 biome rejections and compares complete start NBT
for the 50 accepted sites, including 5,366 jigsaw pieces. One bridge, housing
unit, treasure room and hoglin stable each run through every intersecting
chunk on seeded Nether noise. The 81 chunks cover 5,308,416 block state IDs,
392 feature draws, 34 chest tags, one magma cube spawner and 140 transformed
template entity requests. The Java oracle records entity requests without
adding mobs to a game world.

Five more seed-zero chunks contain overlapping bastion and fortress writes.
The bastion at `(-2159, 1243)` runs before the fortress at `(-2157, 1236)`.
The structural pass agrees on 327,680 state IDs, 93 fence updates, both
references and each structure's draw count. Ordinary biome features are
disabled in this comparison.

Seven naturally decorated chunks from the four bastion styles round-trip
through five Anvil regions. The bridge at `(-432, -257)` has a reference in another
region. The checks include all four loot tables, the spawner, deferred mobs
and restoration of an identical fortress-only chunk.

### Monster room comparisons

Run `cargo test --locked --test terrain_ores_parity --test generation_parity monster_rooms -- --ignored`
with JDK 25 and the patched Java sources. The
[controlled comparison](../../tests/terrain_ores_parity.rs) uses
[Canvas feature placement](OreDump.java) across five grids and four seeds.
It covers plains, deep dark, a mixture of biomes and positions near the
world border. The checks include 45 source draw counts, 405 destination
volume checksums, 45 serialized chests and 25 spawners. The spawners
include 16 zombies, five spiders and four skeletons.

The [natural terrain comparison](../../tests/generation_parity/rooms.rs)
uses [Canvas biome filling, terrain and carving](MonsterRoomPopulation.java)
on fresh 5×5 windows with seed zero. The Java harness uses an empty
structure context and runs the supported subset of the sorted biome
placements for the inner nine sources. It supplies configuration and
world accessors in memory. The three targets have no structure references.
After an Anvil round trip the test compares 294,912 state IDs and all six
chest and spawner records. The chest at (112, -42, -104) is generated
before the skeleton spawner in chunk (6, -7). Chunk (4, -6) holds both a
zombie room at Y 68 and a spider room at Y -32. Restoring the previous
profile reproduces its original terrain and metadata. Overlapping structure
starts, alternate schedules and the missing biome features can change the
result in other worlds.

Java reloads the six saved records with `BlockEntity.loadStatic` and runs
the chunk packet codec on a mock chunk with empty sections and heightmaps.
The test compares the complete `BlockEntityInfo` lists byte for byte with
Rust's packets after Anvil reload. These include each spawner's
`getUpdateTag` after Paper sanitization and three absent chest tags.
[Native tests](../../tests/chunk_wire.rs) inject private fields at multiple
depths and check the fallback for malformed or unsupported records.

With the dedicated snapshots prepared, run
`cargo test --locked --release --lib dedicated_monster_rooms_keep_dungeon_chests_across_restart -- --ignored`.
The [save test](../../src/play/world/save.rs) generates the seed-zero
chest in chunk (7, -7) under both dedicated stages. It reverses the
structure setting on restart, checks the saved table and seed, unpacks
the loot once and compares all 27 slots after another disk read.

### Bastion piglin brutes

After exporting the Nether inputs, run
`cargo test --locked --test bastion_brutes_parity -- --ignored`.
The [Java comparison](BastionBrutes.java) places template entities, finalizes
the actual mobs and saves their NBT using a controlled level. The
[Rust helper](../../src/generation/brute.rs) accepts a pending brute request,
destination chunk, UUIDs and random stream. All 38 saved compounds from
four bastions and the next random draw for each match.

The batch comparison checks another 38 brutes in 23 destination chunks
using `ChunkEntitySlices` and separate controlled level and UUID streams
per destination. It includes Paper metadata and UUID generation through
`Mth.createInsecureUUID`. Java reopens all four Nether entity regions
written by Rust and checks every brute. Rust also schedules a callback
for each of the 38 saved mobs and checks that it runs on its chunk owner.

The [save step](../../src/generation/brute/promote.rs) commits the entity
records and a per-chunk receipt together in a locked disposable copy. It
removes supported requests from the in-memory terrain queue after success.
Use `ChunkRandom::new(generator.seed(), terrain.pos())` for each chunk.
The harness seeds the level stream with the generator seed XOR the packed
chunk coordinates and the UUID stream with the bitwise complement.
Promotion rejects another chunk's streams. A replay consumes no draws,
so a restart with a stale queue cannot shift the next chunk's UUIDs.

The [native tests](../../tests/bastion_brutes_parity/native.rs) cover a
restart across a region boundary, concurrent workers, rejected writes,
[activation on the entity-ticking owner](../../src/generation/brute/active.rs)
and retirement on unload. Keep one active collection per dimension and
deliver the current saved batch. The owner checks membership in that
collection and accepts callbacks only. It cannot detect a stale snapshot
delivered after unload or scan unloaded chunks for UUID conflicts.

This opt-in harness expects the caller to supply terrain from the same
world and seed. It does not check the copied terrain region or save that
queue to disk. Recovery depends on retaining the Rust receipt in the
entity region. Java can read that tag and may discard it on a rewrite.
Automatic play integration, movement, AI, vanilla random ordering across
other mobs and plugin spawn events remain open.

### Combined Nether decoration

`generation_parity` also compares `Generator::with_bastions()` with the
pinned Java generator across 35 targets and three seeds. Each Java case
uses a fresh 5×5 window of in-memory chunks. Canvas creates references and
biomes and builds terrain for this window, then runs
`addVanillaDecorations` for the inner 3×3 sources in Z-major order. The
test checks that all 37 Nether placed features were invoked across the
suite. A feature can run without placing blocks.

After a separate Anvil round trip for each target, Rust compares 2,293,760
block state IDs, 21 references each for bastions, fortresses and fossils,
142 scheduled fluid ticks, 26 block entities, 88 deferred mob requests and
581 post-processing offsets. The cases include all four bastion styles,
two double-fortress chunks, eight chunks referencing both a bastion and a
fortress, and one more at `(-176, 215)` referencing all three structures.
At `(-238, -294)` the fossil affects blackstone wall shapes. At
`(-196, -156)` a bone interrupts a fortress support. The comparison at
`(-372, -1056)` checks that surface fluid marks precede fence updates in
the correct column order.

The Java harness uses in-memory adapters for level and configuration
access, records scheduled ticks and captures template mob requests. These
cases do not exercise Bukkit events, live spawning, alternate scheduling
orders, later tick execution or custom feature seeds.

The main density tests use empty structure and blending contexts. Additional
structure pieces, other terrain adjustments, existing-world upgrades, other
decoration features, entity population, lighting and live post-processing
are separate stages. Passing these cases does not establish full
world-generation parity.
