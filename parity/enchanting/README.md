# Enchanting tables

Use JDK 25 after applying the Canvas patches and generating the vanilla registry snapshot.

```sh
./gradlew --no-configuration-cache -I parity/enchanting/trace.gradle :canvas-server:rustoliaEnchantingDump
cargo test --locked --test enchanting --test enchanting_parity -- --include-ignored
cargo test --locked --test play_parity canvas_enchanting_table -- --ignored
```

The first command writes `target/registry/enchanting.json`. Local play loads
that snapshot on startup. It includes the menu ID, 77 item enchantabilities,
the 36 ordered entries of the enchanting table tag, their weights, cost
ranges, conflicts and primary items, and block states that provide or
transmit enchanting power. The Canvas option for full chiseled bookshelves
controls whether their four full states count toward shelf power.

## Java comparison

The fixture uses Canvas's `EnchantmentMenu.fillEnchantmentOffers` and
`getEnchantmentList` to check 4,851 offers, including every enchantment
selected behind each clue. It compares 96 bookshelf layouts and settings
against `EnchantingTableBlock.isValidBookShelf`. It also loads the Rust
block entity with Java and compares the complete resaved NBT.

The menu trace drives 42 actual `EnchantmentMenu` instances with mocked
level and player dependencies and unchanged plugin event values. It checks
content, data, open, button and XP packets, including the translated
default title, item components, book conversion, payment failures and
the next random draw. Creative use in this build still spends levels
and changes the seed. It leaves lapis untouched.

## Live socket test

A Java peer places a table in a disposable flat world and adds three
bookshelves. In survival it checks all three offers using the synchronized
Java registries, then verifies the resulting book against Java's computed
enchantments. Missing lapis, a wrong menu ID and a repeated button cannot
spend items or XP. The peer disconnects with the book still in the menu.
The next visit checks inventory, XP and seed recovery, reopens the empty
table and verifies automatic menu closure after removal.

Each viewer owns both input slots. They are returned on close and included
in the inventory saved for disconnect. The live server declines changes
that would leave no space to recover the inputs. Ordinary table block
entities have no saved inventory. The server protects customized data on
removal and does not open named tables or enable edits on copied worlds.

These checks cover ordinary supported stacks and vanilla enchantment data.
They do not cover plugin-modified offers or results, custom titles, table
sound, statistics or advancement triggers.
