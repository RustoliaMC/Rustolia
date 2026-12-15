# Crafting comparison

Use JDK 25 and the patched Canvas sources. Generate the vanilla registry first
with the instructions in [parity/registry](../registry/README.md). Run these
commands at the project root.

```sh
./gradlew --no-configuration-cache -I parity/crafting/trace.gradle :canvas-server:rustoliaCraftingDump
./gradlew --no-configuration-cache -I parity/consumption/trace.gradle :canvas-server:rustoliaConsumptionDump
cargo test --locked --test crafting --test crafting_parity -- --ignored
cargo test --locked --lib -- --include-ignored play::game::eating crafting::stew::tests
```

The exporter writes `target/registry/crafting.json` from the actual server
recipe manager and loaded item tags. It preserves recipe order and records
the protocol and data versions. The test runs the exporter with an additional
temporary path, generating 3,114 positioned 2×2 and 3×3 grids. Java resolves each
grid using `RecipeManager.getRecipeFor`, then assembles the result and
calculates remaining items. Rust compares the winning ID, result, remainders
and consumed grid. Separate tests check stacked ingredients and full inventories.

The pinned vanilla data contains 1,266 crafting recipes. The resolver
loads all 1,266 entries, with 1,263 distinct winners in the grid fixture.
The decorated pot and firework rocket each have a second plain recipe shadowed
by the earlier special recipe. The final winner, map extension, needs a live
map index and is checked in a separate world-backed comparison.
The comparison includes all six armor dye recipes
and decorated pots made with plain bricks, a brick with a repair cost or an
angler pottery sherd. It checks saved components, stack bytes, creative
patches and click hashes for these results. This fixture covers neither
plugin recipes nor custom data packs.

## Books, fireworks and maps

```sh
cargo test --locked --test books_parity --test fireworks_parity --test maps_parity -- --ignored
cargo test --locked --test cartography_parity -- --ignored
```

[BookTrace.java](BookTrace.java) exercises 28 cloning grids. The
[Rust replay](../../tests/books_parity.rs) compares 15 matches and 13
rejections. It checks consumption and remainders, including stacks of
originals, and verifies 76 input books using saved NBT, creative patches
and predicted menu clicks. The plain-text subset includes optional
filtered variants. A [live client](../play/) edits a draft, signs the
off-hand book and retrieves both generations after a restart.

[FireworkTrace.java](FireworkTrace.java) records 62 stars, 65 fading
results, 32 rockets and 20 rejected grids. The [comparison](../../tests/fireworks_parity.rs)
includes all 16 dyes, five shapes, effect order, three flight durations
and up to seven stars. It checks the items and their saved and network
representations. Flight, effects in the world and damage are separate.

[MapTrace.java](MapTrace.java) checks five fresh maps, seven successful
extensions, a clone, seven rejected grids, the scale cap, saved state
and restart. [Rust](../../tests/maps_parity.rs) compares all 13 saved
maps and the ID counter. A preview carries a temporary scaling action
that is absent from saved data. The Java stack hash codec cannot encode
this action, so the preview comparison checks bytes and rejects creative
imports. The [socket test](../play/) checks a survival transfer, terrain
sampling and pixel checksums after restart.

[CartographyTrace.java](CartographyTrace.java) exercises 15 menus, including
full inventories, a partial duplicate transfer, creative clones and rejected
inputs. The [Rust replay](../../tests/cartography_parity.rs) checks preview
bytes, completed stacks, click hashes, changes to both inputs, the cursor,
eight sound triggers and all 23 saved maps plus the ID counter. A separate
[client](../play/) checks sound packets and reopens duplicates, a locked
copy with unchanged pixels and a zoomed map after restarting the server.

## Banner duplication

The Java trace covers all 16 base colors with one to six layers. Each blank
has a repair cost that the duplicate must discard. The comparison checks
the winning recipe, the copied patterns, the original banner's slot, stack
bytes, creative patches and click hashes. It also tests mixed colors, two
patterned inputs, seven layers, an extra blank and two plain banners.
The [stacked input test](../../tests/crafting.rs) uses a named stack of 16
patterned banners. Each craft consumes one blank and preserves the source
stack, name and repair cost. Unknown pattern holders fail before any edits.

## Shield decoration

The Java trace checks a plain white banner, a seven-layer banner replacing
an existing base color, and three layers applied to a damaged shield. It
compares the saved result, stack bytes, creative patches and click hashes.
It also checks rejection of a patterned shield, an extra banner and a stone
target. The [stacked input test](../../tests/crafting.rs) checks that one
banner is consumed and the shield keeps its name, damage and repair cost.
This comparison covers the visual crafting result only.

## Renamed stone discrepancy

The [Java probe](CraftingDump.java) separately replays three inputs from
[ShapelessRecipeMatchTest](../../paper-server/src/test/java/io/papermc/paper/inventory/recipe/ShapelessRecipeMatchTest.java#L163).
It records the original JUnit expectations, the actual result of
`ShapelessRecipe.matches` and both input stacks in `renamed-stone.json`.
These synthetic cases are separate from the 3,114 vanilla grids.

| First stack | Second stack | Paper test expects | Canvas returns | Rust returns |
| --- | --- | --- | --- | --- |
| Stone named Fancy | Plain stone | Match | Match | Match |
| Stone named Fancy | Stone named Fancy2 | No match | Match | Match |
| Plain stone | Dirt | No match | No match | No match |

The test’s four-argument constructor selects the [Canvas non-Bukkit
matcher](../../canvas-server/minecraft-patches/sources/net/minecraft/world/item/crafting/ShapelessRecipe.java.patch).
It assigns the first stone to the predicate and matches the second by item
type, even when renamed. The [Rust comparison](../../tests/crafting_parity.rs)
uses an isolated recipe with two stone ingredients because this specific
predicate only checks the stone item ID. It checks preview, consumption
and unchanged inputs after a miss. The upstream failing assertion remains
enabled. Arbitrary plugin predicates and Bukkit’s separate matching path
remain outside this comparison.

## Suspicious stew and tipped arrows

[CraftingComponents](CraftingComponents.java) records 52 stew results across
all 17 flower recipes. The mushroom tag allows two of the same mushroom or
one of each. It also records 47 tipped arrow results, one for every registered
lingering potion plus the default empty contents. The arrows inherit the
potion contents and discard the source bottle’s repair cost. For all these
stacks the [comparison](../../tests/crafting_parity.rs) checks Java item NBT,
clientbound stack bytes, creative patches and container click hashes.

The Java probe runs the real stew and food listeners against an isolated
player with uncancelled food events. Rust compares the predicted effect
removal, active effect packet and saved NBT, bowl remainder, nutrition,
saturation and periodic effect timing. The probe checks the effect type’s
tick predicate directly and runs Saturation and Wither on the test player.
It also compares the server-side attack damage modifier from Weakness and
the mobility restriction check for Blindness.
The [in-memory play test](../../src/play/game/eating/stew_tests.rs) checks
veto and retry, packet order and the seven Saturation and three Wither
pulses. A [disposable save](../../tests/crafting.rs) covers shift crafting,
hand changes, the resulting bowl and an active effect across reloads.
The [Java socket test](../../tests/play_parity.rs) crafts allium stew,
quick-moves it to the hotbar and reconnects after a server restart. Eating
the saved stew in survival grants 60 ticks of Fire Resistance, raises food
from 10 to 16 and leaves a bowl.

The stack codec accepts a single entry from the ten vanilla stew effects
with a duration of 1 to 72,000 ticks. The default duration of 160 ticks
uses the canonical saved form with the duration field omitted.
Custom lists, complete combat behavior, arrow flight and hit effects and
plugin edits of component-bearing items remain open.

## Preview and closing order

The [loopback client](../play/LocalClient.java) checks preview packet
state IDs during quick crafting. Removing the eighth ingot from a full
table briefly selects the iron nugget recipe before clearing the result.
When the player leaves range, the cursor returns first and fills a partial
offhand stack. The two grid cells then return to inventory. Reconnecting
checks the saved counts.
