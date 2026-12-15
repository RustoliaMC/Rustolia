# Farm animals

These checks cover cows, pigs, sheep and chickens in native Rustolia worlds.
From the repository root, use JDK 25, the assembled Canvas sources and a
matching [vanilla registry snapshot](../registry/).

## Java comparison

```sh
cargo test --locked --lib mobs::animal_comparison::farm_animals_match_canvas -- --ignored --exact
```

The [Rust replay](../../src/mobs/animal_comparison.rs) runs
[AnimalTrace.java](AnimalTrace.java) in a temporary directory and compares
the results with Rust. All **7,261 rows** matched.

| Cases | Comparison |
| ---: | --- |
| 6,632 | Each species' `isFood` result for all 1,658 default item stacks, with 11 accepted combinations |
| 8 | Standing width and height for an adult and a baby of each species |
| 81 | Sheep feeding, ticking, grazing and love resets, including age, forced growth, baby status, love timer and breeder UUID |
| 28 | Golden dandelion interactions across all four species, with 16 accepted uses and 12 blocked by adulthood or cooldown |
| 512 | All 256 ordered pairs of wool colors with two seeds each, comparing `DyeColor.getMixedColor` and the next random long |

The probe loads vanilla recipes and tags. Mockito supplies isolated entities,
metadata and surroundings. Locking and unlocking both reset age to −24,000
ticks, keep accumulated forced growth and start a 40-tick cooldown.
Unlocking preserves persistence. Sheep cases sample ticks 1, 39, 40 and 41.
Java also checks survival and creative item counts and two
cancelled `PlayerToggleEntityAgeLockEvent` callbacks through a mock plugin
manager. Those vetoes are Java-only checks.

## Live calf and restart

```sh
cargo test --locked --test play_parity canvas_cow_breeding_and_calf_feeding_survive_restart -- --ignored --exact
```

The [Java packet client](../play/LocalClient.java) visits one disposable
Rust server world three times, restarting the server between visits.

1. Feed two adult cows wheat in survival. Check both parents' heart events,
   the birth event, wheat counts and one calf with baby metadata.
2. Feed the calf, check the growth particle and verify that trying to milk
   it leaves the bucket empty. Lock growth with a golden dandelion.
3. Check the restored lock metadata and unlock the same calf. Both toggles
   check the sound, particle, metadata, one flower consumed and a held-slot
   correction on immediate reuse.

The [Rust harness](../../tests/play_parity.rs) compares the calf UUID across
visits and reads `rustolia.mobs.dat` after each stop. It checks exactly three
cows, cleared love timers, both parents' cooldowns and the calf's age, forced
growth, lock and persistence fields.

## Feeding callbacks

The [plugin client](../../tests/plugin_launcher.rs) feeds an adult cow
with both hands. A listener cancels the first `EntityEnterLoveModeEvent`.
The cow consumes wheat, and the next event sees no breeder. The next
two attempts use an edited duration of −37 ticks and then the maximum
signed 32-bit value. The third callback checks the previous breeder
and duration. Only positive timers count down.

## Native checks and limits

```sh
cargo test --locked --lib -- --include-ignored mobs::age::tests young_farm_animals follow_parent_ breeding_orbs_start spawn_egg_matches_live_species
```

Native tests cover maturation and save validation, baby bounds, eye heights
and death rewards, following nearby adults across active chunk boundaries,
and breeding XP orbs with the child's UUID and optional breeder. The
[in-memory interaction test](../../src/play/game/husbandry/egg_tests.rs)
uses a plain sheep spawn egg on a dyed adult and a lamb. It checks inherited
wool color, survival and creative counts, and rejection of a cow egg and a
custom-named egg. This path excludes copied worlds and eggs with components.

[Food targeting](../../src/play/world/mobs/tempt.rs) checks nearby players
in the loaded region, including both hands, crouching and visibility.
Pigs also follow a carrot on a stick. Breeding takes priority over
following a lure. A baby follows a suitable nearby adult when no player
is tempting it.

The live breeding run covers cows. These checks do not establish full AI
or pathfinding parity, custom recipe behavior, live Bukkit
offspring or age-lock callbacks, or rendering in a stock game client.
