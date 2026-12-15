# Armor and damage trace

With JDK 25, the patched Canvas sources and the vanilla registry snapshot,
run the following commands.

```sh
./gradlew --no-configuration-cache -I parity/armor/trace.gradle :canvas-server:rustoliaArmorDump
cargo test --locked --test armor --test armor_parity -- --include-ignored
```

The exporter reads the player's base attributes, 38 head, chest, leg and
foot items, and 51 damage types from the pinned Java registries. It writes
format 2 of `target/registry/armor.json`, including damage tags and the
armor enchantability tag. Rust verifies the version, item slots,
durability, modifier IDs and damage type order against the vanilla registry.

The trace exercises 1,084 hits with real equipment, registry damage sources,
`LivingEntity.handleEntityDamage`, `Player.actuallyHurt` and
`ItemStack.hurtAndBreak`. It checks the final health loss, exhaustion,
remaining durability, random stream, breakage, attribute and break packet
bytes. The first 255 enchanted cases cover Protection, Fire Protection,
Feather Falling, Blast Protection, Projectile Protection, Unbreaking,
Frost Walker immunity and the protection cap. Another 255 hits apply
Resistance levels I through V to enchanted gear. A further 153 use
partial or full absorption points, with and without Resistance. The final
case compares a five-point pearl hit with Feather Falling IV, Protection IV
and Projectile Protection IV. It checks the extra rounding step when the
float modifier enters the Bukkit damage event.
Mockito supplies the level, equipment lookup and plugin dispatcher.
Plugin changes and shields remain outside the comparison.

Use `Armor::immune` before cooldown and `Armor::hurt_with_effects` after
game-rule and cooldown checks. The latter debits absorption before
returning the health cost. `Armor::hurt_with_random` defaults to no effects. `Armor::hurt` seeds an independent stream
when Unbreaking is present. Apply exhaustion when health damage is positive. Publish changed slots in player inventory order,
broadcast break events for broken pieces and resync armor attributes when
the equipment changes. See [enchantments](../enchantments/README.md) for stack codecs,
attribute effects and Mending.
