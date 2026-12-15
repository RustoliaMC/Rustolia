# Grindstone

Use JDK 25 after applying the Canvas patches and exporting the registry snapshot.

```sh
./gradlew --no-configuration-cache -I parity/grindstone/trace.gradle :canvas-server:rustoliaGrindstoneDump
cargo test --locked --test grindstone --test grindstone_parity -- --include-ignored
cargo test --locked --test play_parity canvas_grindstone -- --ignored
```

The first command creates `target/registry/grindstone.json`. The export
includes minimum costs for levels 1 through 255 of every registered
enchantment and the two members of the curse tag. The resolver keeps
curses and removes other enchantments. When both items have the same
curse, the first item's level wins. The resulting repair penalty
depends only on the number of retained curses.

## Coverage

The Java fixture drives 478 `GrindstoneMenu` instances and checks 1,434
complete content packets. It covers all 84 damageable item types, 43
enchantments, named books, high levels, mixed curses and invalid inputs.
It invokes the actual result slot's private XP calculation before the
menu consumes its inputs and compares both the award and the next draw
from a seeded random stream.

A Java socket peer places a grindstone and disenchants an Efficiency I
book in survival. It verifies the preview gives no experience, the output
is a plain book and a repeated click cannot collect another. The player
collects a single XP orb and rechecks XP and inventory on restart. The
owner confirms the station still exists before creating orbs at the
block center, with the triggering player's UUID and the GRINDSTONE
reason on fresh orbs.

## Limits

The fixture mocks the player, level and prepare-event bridge. Plugin
changes to results or XP, sounds and statistics are outside this check.
Custom books combining active and stored enchantment components are
rejected. A result transfer requires space for the whole output.
Live awards use a fresh random source and the regular world orb settings.
