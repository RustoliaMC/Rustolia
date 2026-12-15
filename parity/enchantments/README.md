# Item enchantments

After generating the normal registry and crafting snapshots, run the Java
and Rust comparisons with JDK 25 and patched Canvas sources.

```sh
cargo test --locked --test enchantments --test enchantments_parity -- --include-ignored
```

The Java fixture loads the pinned registries, decodes the Rust stack bytes
and produces Java item NBT, normal and creative patch bytes, and hashed
click predictions. It includes a pickaxe repair using both curses and an
enchanted book with every registered enchantment. Java's regular and
length-delimited component encodings have separate checks.

The effect fixture compares seven client attribute packets' fields and
modifiers over eight gear profiles. It runs 1,280 air-supply changes, 32
mining-speed checks, 96 Unbreaking calculations, and 42 Mending scenarios.
The comparison includes the order of repaired equipment and the next
random draw. See [armor](../armor/README.md) for enchanted armor hits.

`Item::enchantment` reads active levels. `Item::stored_enchantment` reads
stored levels on books. Setters accept registered names and levels 1 to
255, with 0 removing a level. The map is kept as a compound in player,
chest, furnace and ground inventory saves. Unsupported patches cannot
enter the supported menu codec.

`Passives` reads levels from equipped slots and the selected main hand.
Its attribute packet also restores defaults after unequipping an item.
Call `mend` once per collected orb and award the returned remainder.
The implementation widens the repair cost multiplication for oversized
plugin awards to avoid creating XP through signed integer overflow.
The trace uses unchanged plugin event values. Conditional location
effects, projectile and combat triggers, and arbitrary custom enchantment
definitions are outside this fixture.
