# Anvils

Use JDK 25, patched Canvas sources and the vanilla registry snapshot.

```sh
./gradlew --no-configuration-cache -I parity/anvil/trace.gradle :canvas-server:rustoliaAnvilDump
cargo test --locked --test anvil --test anvil_parity -- --include-ignored
cargo test --locked --test play_parity canvas_anvil -- --ignored
```

The dump writes `target/registry/anvil.json`. Its 1,657 item entries
include default display names, allowed repair materials and enchantment
eligibility. All 43 enchantments contribute costs, maximum levels and
conflicts. The snapshot uses the Java server's default language when
comparing a rename with an unmodified item's name.

## Reference coverage

The fixture drives 566 Java `AnvilMenu` cases and compares 1,698 sets of
content, cost and experience packets. It exercises all 171 pairs of
repairable items and materials, every registered enchantment, sacrificial
repairs, book merging, conflicts, rename-only discounts, high prior work
penalties, creative bypass and insufficient experience. It also compares
the 12 facing and wear transitions, literal custom name NBT, ordinary and
creative stack codecs and client click prediction hashes.

The Java player and level are mocked. The prepare-event bridge puts
the unchanged computed result in the output slot. Plugin overrides,
chat filtering services and block damage event listeners are outside
this test.

A Java socket peer places an anvil, repairs and renames a pickaxe and
checks the price, prior work penalty and XP. It disconnects with unused
material in the menu. After a restart it verifies the tool, material,
XP and station state. Each survival take makes the ordinary 12% wear
roll. The owner rechecks the original state before applying wear.

## Limits

The live server supports plain names of at most 50 UTF-16 units.
Unsupported rich text and other component patches are protected.
Placements requiring custom block entity titles are unavailable.
A take that would only move part of a renamed stack is declined to
avoid losing items. Automatic collection never collects an unpaid
preview. Falling anvils, sound, statistics and configurable plugin
overrides are outside this scope.
