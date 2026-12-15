# Smithing table

Use JDK 25 after applying the Canvas patches and generating the vanilla registry snapshot.

```sh
./gradlew --no-configuration-cache -I parity/smithing/trace.gradle :canvas-server:rustoliaSmithingDump
cargo test --locked --test smithing --test smithing_parity -- --include-ignored
cargo test --locked --test play_parity canvas_smithing -- --ignored
```

The export writes `target/registry/smithing.json`. It uses the loaded
recipe manager's three property sets, ingredient predicates, assembled
outputs and trim providers. The registry snapshot supplies the protocol
IDs for trim materials and patterns.

## Coverage

The fixture compares all 7,733 combinations of 19 templates, 37 base
items and 11 additions against `RecipeManager.getRecipeFor` and the
recipe's own `assemble`. The 5,754 valid results cover 12 netherite
upgrades and all 18 trim patterns on 29 armor items.

The second comparison covers 489 real `SmithingMenu` instances with
1,956 full content packets and 1,956 recipe error packets. It includes
duplicate trims, changing trim material, invalid grids, taking results,
stacked ingredients, name, damage, enchantment and repair cost retention.
It also checks a Java-saved stack, creative and ordinary component codecs,
and a click prediction using the Java component hash.

A Java client places a table, switches to survival and trims a damaged,
enchanted chestplate. It verifies that repeating a trim raises the error
flag and spends nothing, upgrades the chestplate to netherite and
disconnects with ingots in the table. The second connection checks the
upgraded armor and unspent materials after a server restart.

## Limits

The standalone menu comparison mocks the world, player and Bukkit
prepare-event bridge. The live server supports its ordinary component
set and registered trim references. Inline trim definitions, custom
recipes, plugin result changes, recipe awards, statistics and sounds
remain outside this implementation.
