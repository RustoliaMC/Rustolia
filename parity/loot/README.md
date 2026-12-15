# Survival block and chest loot

Use JDK 25 and the assembled Canvas sources. The export task loads vanilla
registries through `RegistryDump.load()`, including tags and component
initializers. It encodes each eligible block's resolved loot table and the
named predicates with their actual Minecraft codecs. It writes item tags
alongside the rules. No world or game server is started.

```sh
./gradlew --quiet --no-configuration-cache -I parity/loot/trace.gradle :canvas-server:rustoliaLootDump
cargo test --locked --test loot_parity -- --ignored --nocapture
```

The first command generates the ignored `target/registry/loot.json`. The
second regenerates it, creates `target/registry/vanilla.bin` if absent, and
compares Rust against Java. Regenerate both snapshots after changing the
pinned runtime. No generated vanilla tables belong in source control.

## Contract

`LootTables::drops` accepts a registry snapshot, a chunk palette state and
the selected item before tool wear. `Some(vec![])` means the tool or table
produced no loot. `None` denotes an unsupported case, including a required
random draw. Use `drops_with_random` with a mutable `RandomSource` for both
random and deterministic cases. It advances the caller's stream only for
completed evaluations. There is no implicit self-drop fallback.

The evaluator supports a single rolled entry per pool, multiple pools,
ordered alternatives, exact block properties, item and tag checks, tool
enchantments, boolean conditions, random chance, chance tables, count
modifiers, limits and Fortune bonuses. The player is present, luck is zero
and no explosion radius is supplied.

## Snapshot compatibility

The current format 3 export contains 1,159 block entries. Both the
[dedicated launcher](../../scripts/start-rustolia.sh) and the
[plugin launcher](../plugins/launch.sh) regenerate older loot caches.
If a format 3 file is missing a table, that block remains unsupported.
Run `rustoliaLootDump` above to regenerate the file.

The [loader](../../src/loot/read.rs) also accepts earlier snapshots from
this pin. It recognizes the two format 1 layouts by table and sign counts
and derives omitted rules in memory. For format 2 it derives only a missing
`minecraft:chiseled_bookshelf` rule. That requires 1,158 entries, all 52
expected sign variants, the lectern, comparator, barrel, hopper, brewing
stand, enchanting table and Ender Chest tables, and the pinned glass
Silk Touch rule. The shelf uses that rule with its own item and random
sequence. Existing tables stay intact. The harvest comparison exercises
all three older layouts and checks that a partial format 3 file stays
unsupported for the missing blocks.

## Differential scope

The Java fixture uses the vanilla correct-tool rule and real
`ItemStack.isCorrectToolForDrops`, `LootParams`, `LootContext` and
`LootTable.getRandomItemsRaw`. Mockito supplies the level, server and player
for those calls. The Paper luck switch uses its default. Each case compares
ordered nonempty enabled stacks and the next integer from the same seeded
legacy random source. The fixture calls `getExpDrop` with a separate seeded
level random source and checks the award and next draw, including the
Silk Touch branch.

The pinned trace contains 14,481 cases across 1,158 block types. It
includes each default state and additional states of slabs, doors, crops,
snow, candles, pickles, eggs, vines, cane, lecterns and chiseled bookshelves.
The nine profiles cover an empty hand, wood, iron and diamond pickaxes,
shears, an iron sword, a diamond shovel, Silk Touch I and Fortune III.
There are 5,827 empty outcomes and 290 cases consuming loot randomness.
46 harvests yield experience.

The [harvest comparison](../../tests/loot_parity.rs) passed all nine
spawner cases independently of the exported item tables. No tool yields
an item. Only the five pickaxe profiles earn XP. Seeds 61 and 62 give
the lower and upper bounds of 15 and 43 XP with Fortune and Silk Touch
respectively. Seed 186643064605892 forces the first bounded draw to retry
and awards 37 XP. The next level draw is checked in every case.

The fixture also covers ordinary chests and the three furnace blocks with
no custom name. Unsupported block entities, moving pistons, tall grass and
large ferns require extra world context. They remain unsupported, as do
unrecognized predicates, modifiers, custom tool rules and overstacked
output. The fixture does not
exercise tool damage, block callbacks, plugin events, orb pickup, item entities,
the server's named sequence storage or multiplayer pickup.

### Chiseled bookshelves

The [harvest trace](LootDump.java) checks all 256 combinations of four
facings and six occupied-slot flags with each of the nine tool profiles.
Only the Silk Touch pickaxe yields the shelf item, one per state. The
[world owner](../../src/play/world.rs) handles the stored books separately
when removing a supported shelf in a native world. The harvest trace
supplies no block entity, so these 2,304 checks cover only the shelf item.

The [shelf comparison](../../src/chunk/bookshelf/comparison.rs) covers
200 hit tests, 17 inventory operations and 13 hopper transfers, including
saved contents, visible slots and comparator output. The
[socket test](../../tests/play_parity.rs) checks main-hand and offhand
insertion, restart, an update seen by both players and a single enchanted
book dropped when the player's inventory is full. It removes books
through the front face and leaves the shelf standing.

```sh
cargo test --locked --lib chiseled_bookshelf_hits_storage_hoppers_and_comparator_match_canvas -- --ignored
cargo test --locked --test play_parity canvas_chiseled_shelf_face_slots_survive_restart_and_drop_overflow -- --ignored
```

## Generated chest loot

Run both chest comparisons with JDK 25 and assembled Canvas sources. The
dungeon comparison reads the enchantment tag order from the vanilla registry
snapshot. Skip the first command if that snapshot already matches the pin.

```sh
./gradlew --quiet --no-configuration-cache -I parity/registry/dump.gradle :canvas-server:rustoliaRegistryDump
cargo test --locked --lib loot::treasure::comparisons -- --ignored
```

Both [Rust tests](../../src/loot/treasure/comparisons.rs) passed against
one shared [Java trace](Treasure.java). It calls `LootTable.fill` on empty
single chest block entities using the two loaded vanilla tables. The mock
plugin manager receives one unchanged `LootGenerateEvent` per fill. The
tests compare all 27 slots in order, including empty slots, item identifiers,
counts and component patches. They reject unexpected components.

| Vanilla table | Nonzero seeds | Slots compared | Distinct items |
| --- | ---: | ---: | ---: |
| `minecraft:chests/buried_treasure` | 128 | 3,456 | 17 |
| `minecraft:chests/simple_dungeon` | 8,192 | 221,184 | 26 |

For **each table**, the fixture also fills three zero-seed chests in each
of eight worlds. Each comparison checks another 648 slots and both
serialized random state words after every fill. The fixture tests loot
selection and placement within the inventory. It does not generate terrain.

### Buried treasure

The 128 seeded chests include 118 water breathing potions. The tests
check the potion type. In a separate dedicated trial with world seed zero,
a Canvas protocol peer opened the chest at (-1719, 61, -951). Its 27 slots
matched the trace for loot seed `-630752490597695719`.

### Dungeon chests

The 8,192 seeded monster room chests include 1,163 enchanted books.
Each book has one `minecraft:stored_enchantments` entry. Comparing its
identifier and level covers all 40 enchantments in `minecraft:on_random_loot`
and all 119 eligible combinations of enchantment and level.

A separate loopback check used a newly generated dedicated world with
seed zero. A Java client saw the expected 54 slots across the two chests
at (68, 68, -91) and (67, 68, -95). It moved a Flame I book and a name
tag into the player's inventory. After a flush and restart the items
remained in the inventory and both chest slots stayed empty.

### First access and persistence

Run the broader chest checks, including the Rust restart tests, with
`cargo test --locked --lib treasure -- --include-ignored`.

The first successful open converts the pending table into ordinary slots.
A blocked lid prevents opening. A spectator trying to open an unblocked
pending chest receives the red denial overlay and leaves it sealed. A live
comparator can also trigger the first fill. Breaking an unopened chest
rolls its contents after the break listener accepts the change. The region
owns each mutation. Concurrent opens reuse the committed contents. The
[restart tests](../../src/play/world/tests/treasure.rs) race two visitors
to each type of chest. In the dungeon case, one visitor removes a Breach II
book. A later open must still show the Thorns III book in its original slot
and leave the removed book's slot empty.

Nonzero `LootTableSeed` values select the legacy generator. A missing or
zero seed uses the world's [named Xoroshiro sequence](../../src/play/world/treasure/sequence.rs)
for that table. All dungeon chests with zero seeds share one stream.
Buried treasure uses a separate stream. Each resumes from its own saved
state in `data/minecraft/random_sequences.dat`. A failed roll leaves the
stream unchanged. Checkpoints update only changed streams and preserve
existing key aliases, extra fields and unrelated sequence entries.

Chunk and sequence files are replaced individually, so a crash between
writes can leave them at different checkpoints. The server accepts only
the generated single chest records for these two tables. Copied worlds
with pending loot, custom tables, modified chest records, Bukkit loot
changes and automatic refills remain outside this path.
