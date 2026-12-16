# Rustolia

Rustolia is a Rust port of the pinned Canvas server for Minecraft Java 26.3, protocol 777. **This is a local prototype.** See the [porting plan](PORTING.md) for current work and the [parity reference](PORTING-REFERENCE.md#recorded-behavior-and-gaps) for earlier comparisons with Canvas.

## Start a local server

Use stable Rust with Cargo, a C compiler, make, Perl, JDK 25 and a Git checkout with author details configured. The first build needs network access. From the checkout, run

```sh
scripts/start-rustolia.sh
```

The launcher prepares the pinned server data, builds Rustolia in release mode and starts a loopback listener. When the terminal prints `Ready on`, join that address in a Java 26.3 client. The default address is `127.0.0.1:25565`. Use `stop` or Ctrl+C to save and exit. Run the same command to reopen the world.

- Pass a server directory as the first argument to keep separate installations. The default is `Rustolia-server/`. Relative paths start at the checkout root. Use a new directory or a disposable copy. Keep original Java saves separate.
- A fresh installation writes `server.properties` with online authentication enabled and the whitelist off. In a supplied file, an omitted `white-list` defaults to true on this Canvas revision. Existing settings stay untouched. Online login needs the session service. Public account login and graphical rendering still need verification.
- The default is a seeded Overworld with a saved spawn. Set `level-type=flat`, `amplified` or `large_biomes` before generating the world to select another preset. Fresh seeded worlds include [monster rooms](parity/terrain/#monster-rooms) with loot chests even when `generate-structures=false`. Ordinary [spawners](parity/play/#mob-spawners) count down near a player and can spawn zombies, spiders and skeletons in the dark. The generator implements only part of vanilla terrain and structures. Reopening uses the saved seed and generation profile. A conflicting explicit seed fails before play.
- `server` reads `config/canvas-server.yml`, `config/canvas-worlds.yml` and the selected world’s `canvas-patch.yml`. The [settings table](parity/config/) identifies which options affect the runtime. The default capacity of 20 has yet to be load-tested.
- Try `status`, `list`, `op <player>`, `tick query`, `weather rain 30s` and `save-all flush` in the [host console](parity/console/). A closed stdin leaves the dedicated server running. The old `serve` command handles status only.
- Use `reload-config` to validate configuration and apply supported settings live. Use `workers <count>` to resize the region worker pool and `profiler` (alias `spark`) to see the scheduler policy, worker and region counts, and tick metrics.
- Place directory or ZIP packs in `<world>/datapacks/` before starting a fresh or existing world. Use `datapack list` to see loaded packs and diagnostics, and `datapack reload` to rescan and publish the supported resource overlays.

The launcher reuses local snapshots under `target/registry/`. Use `--refresh` to regenerate them or `--prepare-only` to prepare them without starting a server. With the data ready, `rustolia server [root] [--plugins <path>...]` runs as a standalone Rust process with zero JVMs by default.

`rustolia preflight-plugins <path>...` validates plugin JARs or scans the top level of supplied directories without starting Java. Pass `--plugins` to opt into the experimental JVM plugin adapter in a separate loopback session. It supports compatible Folia or Canvas JARs with `plugin.yml` or `paper-plugin.yml`, including mixed dependency sets.

## Try a disposable world

For the four-slot offline lab with unrestricted commands, run

```sh
scripts/start-rustolia.sh --prepare-only
cargo run --locked --release -- play run/flat 25565
```

Connect to `127.0.0.1:25565` using protocol 777. Keep the listener private. It binds to IPv4 loopback and accepts offline profiles by default. In the [server terminal](parity/console/), use `list` to see who joined, `save-all flush` to save while players stay connected or `stop` to exit. Run the last command again to reopen the world. The Java build produces a local snapshot in `target/registry/`. The Rust play command runs without a JVM.

Start with an empty directory. Each player sees a moving 5 by 5 area of chunks. The server computes sky and block light, checks movement against static collision shapes and supports creative breaking and simple block placement. Try `/help`, `/setblock ~2 ~ ~ glowstone`, `/tp 1576.5 64 40.5` and `/spawn`. Without a configuration directory, all local players have the same command access. With one, use the [host console](parity/console/#operator-access) to manage operators in `ops.json`. Direct block edits reach Anvil before acknowledgement. The server checkpoints simulation changes periodically, on view changes, on disconnect and at clean shutdown. Player files retain confirmed poses, game modes, inventory, equipment and selected slots. Respawn saves the new position and restored health together, even if the client disconnects while loading terrain.

Use `/difficulty` to see the current level or `/difficulty normal` to change it for everyone in the world. Use `/stopwatch create lap`, then `/stopwatch query lap` to time a run. The timer continues during frozen ticks and resumes from its saved value after a restart. Use `/stopwatch restart lap` to reset it or `/stopwatch remove lap` to delete it. Both [commands](parity/commands/) require level 2 on the dedicated server.

To show everyone a progress bar, use `/bossbar add build "Building"`, `/bossbar set build value 25` and `/bossbar set build players @a`. Remove it with `/bossbar remove build`. [Custom boss bars](parity/bossbar/) save player assignments. With the appropriate permission, `/regionbar tps_bar` toggles your [region display](parity/region_bars/). The [locator bar](parity/waypoint/) tracks other players in the same world.

To try [live scoreboards](parity/scoreboard/), run `/scoreboard objectives add wins dummy`, then `/scoreboard objectives setdisplay sidebar wins` and `/scoreboard players add @s wins 1`. Use `/xp add @s 7 points` and `/experience query @s levels` to check player XP. With an iron pickaxe in your hand, try `/enchant @s efficiency 2`. Use `/clear @s iron_pickaxe 0` to count pickaxes without removing them.

Try `/team add Builders`, `/team join Builders` and `/team modify Builders color gold`. Use `/team list Builders` to see the members. The [team commands](parity/commands/#teams) accept one player name or `@s`.

To try [player combat](parity/combat/), put two players in survival and enable `/gamerule pvp true`. Give one a shield with `/give @s shield 1`. Raise it facing the other player, then try a hit from behind. An axe can disable a shield for five seconds at normal tick rate. Use `/scoreboard objectives add pvp playerKillCount` and `/scoreboard objectives setdisplay sidebar pvp` to show player kills.

Use `/give @s oak_slab 8` to start building. Place two oak doors side by side, power an iron door with a lever or put a gate between two [fences](parity/redstone/#doors-gates-fences-panes-and-bars). Stack two matching slabs, place stairs against a corner, strip an oak log with an axe or toggle an oak trapdoor. Iron and copper chains use the clicked face’s axis. An observer pulses when the block it faces changes. Try a lever, three pieces of [redstone dust](parity/redstone/) in a straight line and a redstone lamp. Flip the lever or use a stone button for a 20-tick pulse. A lamp stays on for four ticks after power drops. A copper bulb toggles on each rising edge. A redstone torch inverts its support input after two ticks. Click a repeater to cycle through two, four, six and eight ticks. A comparator reads the level of a water cauldron or the fullness of a chest. These controls work in flat and generated preview worlds. The `redstone.disable-signals` setting in `config/canvas-worlds.yml` lets you switch controls without powering the circuit.

Try `/setblock ~2 ~ ~ chest`, put items in the chest and reopen it after a restart. A second player can see the contents change. Nearby players receive [lid events and sounds](parity/openers/). Place another chest beside the first to form a [double chest](parity/double_chest/). [Barrels](parity/barrels/) also share their contents and can have one to six rows. [Ender Chests](parity/ender_chest/) use each player’s private storage. Try `/gamemode survival` after putting tools and blocks in the hotbar. Survival placement consumes blocks and timed mining wears tools. Adventure restricts building and spectator allows flight through solid blocks. The [loot snapshot](parity/loot/) enables survival harvests for supported blocks and tools. Dropped stacks fall, merge, wait for pickup and survive a clean shutdown.

In a new flat world, try `/setblock ~2 ~ ~ chest` and `/setblock ~2 ~1 ~ hopper`. Put some stone in the hopper, then open the chest. Each transfer moves one item with an eight-tick cooldown. A redstone signal locks the [hopper](parity/hopper/). Try adding a matching chest beside the first to see transfers use both halves.

Use the inventory grid to make planks or place a crafting table for 3×3 recipes. The [recipe loader](parity/crafting/) loads all 1,266 pinned vanilla crafting entries. Two plain recipes are shadowed by earlier special recipes. Some item components and custom recipes remain unsupported. For suspicious stew, combine a bowl, two mushrooms and an allium in the inventory grid. Eating it grants 60 ticks of Fire Resistance. Use a [furnace, smoker or blast furnace](parity/furnace/) to cook with fuel. A [brewing stand](parity/brewing/) can process three bottles using blaze powder and a reagent. Active jobs resume when their chunks tick again. Mining eligible ore and taking cooked results can award experience. A survival player can take fall damage, drown, suffocate, burn, recover health, get hungry, [eat ordinary food](parity/consumption/), die and respawn. The [armor snapshot](parity/armor/) enables mitigation, wear and equipment breakage. [Enchanted gear](parity/enchantments/) changes attributes, mining, damage and durability. Mending spends orb experience on worn equipment before crediting the remainder. At an [enchanting table](parity/enchanting/), try a book and lapis lazuli. Nearby bookshelves affect the three offers. [Anvils](parity/anvil/) repair and rename supported items. [Grindstones](parity/grindstone/) remove enchantments, keep curses and award experience. Use a [smithing table](parity/smithing/) to trim armor or upgrade gear to netherite. A [stonecutter](parity/stonecutter/) offers recipes for the block you put in. Players can crouch, crawl under a ceiling, sprint, swim and freeze in powder snow. Try [drinking potions](parity/effects/), eating a golden apple or clearing effects with milk. Special effects, additional hazards and loot conditions remain open.

As an operator, try `/effect give @s haste 30 1` and mine a few blocks. Use `/effect clear @s haste` to remove it early. To check a shared effect, run `/effect give @a glowing 15` with a second player nearby. The [command notes](parity/commands/#status-effects) list the supported targets. Use a held helmet, chestplate, leggings, boots or elytra to equip it or swap it with what you are wearing.

Try `/give @s ender_pearl 2` in a disposable flat world. Throw a pearl at the ground several blocks away. In Survival a successful teleport costs up to five health points and a second throw has a one-second cooldown at 20 TPS. Try a [splash or lingering potion](parity/effects/#splash-and-lingering-potions) with another player or throw an experience bottle and collect the orbs. [Projectile checks](parity/combat/#thrown-items) cover flight, contact and what the clients receive.

Try `/summon cow ~2 ~ ~` or use `/give @s pig_spawn_egg 1` and click the ground. Cows, pigs, sheep, chickens, cats, witches, zombies, spiders, skeletons, slimes, endermites and silverfish move and take damage in flat and seeded worlds. Fresh dedicated Overworld chunks can also generate animal groups and [occupied swamp huts](parity/terrain/#swamp-huts). Use an empty bucket on an adult cow to get milk. Try dyeing a sheep and using shears to collect matching wool. The color and sheared state survive restart. Sheep can graze to regrow wool. At night, zombies pursue survival players. Skeletons currently use melee attacks. [Mob saves and gameplay checks](parity/play/#living-mobs) cover a subset of these behaviors. The server leaves copied Java mobs untouched.

To try [breeding](parity/animals/), bring two adult cows close together and use wheat on each. Feed more wheat to the calf to speed up growth. A golden dandelion pauses growth. After the cooldown, use another one to resume it. Sheep also eat wheat. Pigs eat carrots, potatoes or beetroots. Chickens accept wheat seeds.

For a [small farm](parity/play/#farming), place water within four blocks of dirt or grass. Use `/give @s iron_hoe 1` to get a hoe, till the ground, then plant `wheat_seeds`. Use `bone_meal` for faster growth. Leave space beside a melon or pumpkin stem for fruit. Plant `sweet_berries` on grass or dirt and use an empty hand to pick the ripe berries.

Place an [oak sign](parity/signs/) with `/give @s oak_sign`. Write on the front, then walk around it and edit the back. Dye and glow ink apply to one side. Honeycomb seals both sides. Use `/give @s lectern` to place a [lectern](parity/lectern/), then put a book and quill with several pages on it. A second reader can watch the page change. Aim at one of the six front slots of a [chiseled bookshelf](parity/bookshelf/) to insert or retrieve a book. A comparator reads the last slot you used. [Respawn anchors](parity/anchor/) accept glowstone and power comparators. Water-protected Overworld anchors can explode in a fully loaded area. Dry blasts and respawn assignment are still missing.

Try signing a book and copying it with a book and quill. The first two generations can be copied. For maps, use an empty map and walk around with it selected. Surround the filled map with eight pieces of paper at a crafting table to zoom out. A new map ID preserves the old map data. At a cartography table, pair the map with a blank map to duplicate it, a glass pane to lock it, or paper to zoom out. The [crafting comparisons](parity/crafting/) also cover firework stars, fade colors and rockets with several effects.

To [grow bamboo](parity/play/#bamboo), plant a shoot on grass or gravel. Stack a second piece on the shoot or apply bone meal. Breaking the support under a stalk starts a collapse that can continue after a restart.

To [grow a tree](parity/play/#saplings), plant oak, birch, acacia, spruce, cherry or jungle on grass or dirt with plenty of space overhead. Apply bone meal several times. A two-by-two square of spruce can grow a giant spruce or pine. Use four jungle saplings for a giant tree with hanging vines. Dark oak and pale oak each require a two-by-two square of their own saplings.

To see [leaf decay and snow](parity/play/#vegetation-and-snow), remove the logs from a generated oak and watch the leaves lose support. Leaves placed by hand stay in place. Stack snow layers on stone and put glowstone beside them to melt them.

Try a [loom](parity/play/#looms-and-banners) with a white banner and blue dye. Select a pattern and take the result. Craft it with a blank white banner to duplicate the design, or use it on a water cauldron to remove the last pattern.

To try a spawner, run `/setblock ~2 ~ ~ spawner` and use `/give @s pig_spawn_egg 1`. Click the spawner with the egg and stay nearby. Leave room for the pigs on well-lit grass.

Place a bed with `/give @s red_bed` and use it to set your personal spawn. Run `/time set night` and have everyone sleep to [skip to morning](parity/respawn/). You can also use `/spawnpoint @s` for a forced respawn or `/setworldspawn` to move the compass target and default spawn.

Try `/gamerule keep_inventory true` to keep items and experience through death. If you disconnect on the [death screen](parity/client_load/), reconnecting restores that state. Clicking Respawn loads a fresh view even when you died at spawn. The server saves all 58 default-enabled rules. Only some have gameplay effects so far. The [fluid snapshot](parity/fluids/) enables delayed water and lava flow, source conversion and hardening in flat and seeded test worlds. Currents push items and experience orbs. Scheduled requests pause outside ticking chunks and resume after reload. With the [targeting snapshot](parity/targeting/), use buckets to place and retrieve source water or lava, or to waterlog ordinary slabs. Use buckets with cauldrons to exchange water, lava and powder snow. Glass bottles draw water one level at a time. Rain and snow fill exposed cauldrons. Water and powder snow cauldrons can extinguish burning players and mobs. Water cauldrons can also wash dyed armor and empty colored shulker boxes.

The [optional JVM plugin host](parity/plugins/) runs a separate local Rust server with explicitly selected, trusted Folia plugins. Its fixture checks phased startup, permission defaults and attachments, join, death, respawn and quit events, unsigned chat, commands, block edits, bucket actions, movement, hand swaps, listener changes to meals and redstone current, and scheduled callbacks. The Bukkit implementation is partial.

An optional third argument to `play` selects a configuration directory. It reads `server.properties`, `config/canvas-server.yml` and `config/canvas-worlds.yml`. See [which Canvas settings affect play](parity/config/). The [configuration guide](parity/configuration/) covers localized codes of conduct and server resource pack offers. For [ground items](parity/drops/), it also reads merge radius and despawn time from `spigot.yml`, plus horizontal merging and wall checks from `config/paper-world-defaults.yml` and the test world’s `paper-world.yml`. With a configuration directory, `online-mode` defaults to true and login uses the session service. The [online login test](tests/online_parity.rs) exercises encryption and signed profile properties with a local test verifier. Public session verification and the stock graphical client remain unverified. Run `cargo test --locked --test play_parity -- --ignored` for the [Java client scenarios](parity/play/).

## Explore seeded terrain

Once the launcher has prepared the snapshots, start a separate preview with an explicit seed.

```sh
cargo run --locked --release -- terrain run/terrain -123456789 25565
```

Reopen with the same seed. Rust regenerates untouched chunks and saves edited or simulated chunks in the preview directory. The terrain pass includes biomes, aquifers, surface materials, carving, ores, sediment disks, springs, grass, flowers, oaks, birches, spruce, pine, fallen logs, occupied bee nests, snow, icebergs, lava lakes, amethyst geodes and buried treasure. A buried treasure chest [rolls its inventory](parity/loot/#buried-treasure) on first access and keeps the remaining items after a restart. Scheduled spring ticks can run when the fluid snapshot is installed. Earlier previews retain their original generation stages. Other structures, additional tree types, bee behavior, full decoration and old-world blending remain open. The selected spawn column is fixed at X 40, Z 40. Its height comes from the generated surface, which may be water. This preview is a disposable test world.

To inspect one partial Anvil chunk, run `cargo run --locked --release -- generate run/sample -9 7 -123456789 overworld`. The command also accepts `large_biomes`, `amplified`, `nether` and `end`. It refuses to replace an existing region. See [generation checks](parity/generation/).

## Inspect and copy an existing save

To upgrade an older Anvil save, stop the server, back up the save, and run `cargo run --locked -- upgrade-world <dir>`. The command upgrades supported save data to DataVersion 5023. On Linux with GNU libc and a filesystem that supports atomic directory exchange, it publishes the upgrade atomically and keeps the original in a sibling directory ending in `.upgrade-backup`. It can recover from `level.dat_old` when the primary metadata is missing or invalid. Rerunning can recover an interrupted publication. Saves with a newer DataVersion are rejected before publication.

To make a copy, use a stopped, backed-up 26.3 save with a full overworld spawn chunk. The copy command requires Linux or Windows for session locking and a fresh destination outside the source tree.

```sh
cargo run --locked -- level /path/to/world
cargo run --locked -- copy-world /path/to/world run/copied
cargo run --locked --release -- play run/copied 25565
```

For the dedicated launcher, stage the copy inside a fresh server directory. With the default `level-name=world`, use `cargo run --locked -- copy-world /path/to/world Rustolia-server/world` and then `scripts/start-rustolia.sh`. Use a different server directory if one already exists.

In the lab example, the copy lives under `run/copied/world`. Pass its parent to `play`. The server uses separate local profiles, retains the copied world's session lock and writes only to the disposable directory. Missing and unfinished chunks appear as read-only void. You can [import a single compatible player](parity/player_data/) while the copy is stopped. Compatible [chests, barrels, furnaces and brewing stands](parity/storage/#existing-storage-in-copied-java-worlds) can be opened and edited. Furnace and brewing timers resume in active chunks. The copy also allows text edits on supported [signs](parity/signs/) and page changes on supported [lecterns](parity/lectern/). The wrapper stores changed maps and scoreboards separately. Supported items and experience orbs are saved in the copy’s [entity regions](parity/storage/). External streams and unsupported block entities remain protected. Initial weather, difficulty and border settings come from the [saved level](parity/level/). The [weather cycle](parity/weather/) advances rain and thunder and saves the timers in the disposable directory. Data packs, general mob simulation, POI and dimension travel remain incomplete. Keep the original save for normal use. [The Java interoperability test](tests/copy_parity.rs) reopens the edited copy and checks the original region bytes.

Only older Rustolia copies with a nonempty `rustolia.items.dat` need [offline migration](parity/storage/#older-rustolia-copies-with-a-separate-items-file). Stop the copy first and run `cargo run --locked -- migrate-ground run/copied`. The migration checks for conflicting entities and archives the original file.

## Measuring progress

During implementation, run `python3 parity/inventory implementation` for a summary or add `--find /raid/` to inspect one area. The [checklist](parity/inventory/README.md#implementation-pass) records the scope of the code in place.

During verification, after applying the Java patches, run `python3 parity/inventory coverage` to count the distinct assembled Java files linked to the [evidence ledger](parity/inventory/evidence.json). The command resolves patch aliases before counting. A link can represent just one tested behavior in a class. The [inventory guide](parity/inventory/#measure-evidence-reach) explains why this percentage cannot establish overall feature parity.

## Performance checks

The [local comparison](parity/perf/) measures Java client latency and binary NBT operations. The optional comparison uses a separate checkout. Rustolia builds and runs independently.

## Other commands

```sh
cargo run --locked -- serve server.properties
cargo run --locked -- flat run/region 0 0
cargo run --locked -- inspect run/region 0 0
cargo run --locked -- runtime 24
cargo run --locked -- demo
cargo run --locked -- status
```

**`serve`** starts the tick executor and a status listener. It reads `server.properties` if present and defaults to loopback for a blank bind address. Type `help` for live chunk, tick and status controls. Use `play` or `terrain` for gameplay.

**`flat`** creates one chunk in a new Anvil region. It refuses to replace an existing region. **`inspect`** reads an Anvil chunk by chunk coordinates without writing. Give both commands the region directory itself.

**`runtime 24`** starts a persistent two-worker executor at 20 ticks per second. Watch the west and east region IDs. A timed chunk ticket joins them, then expires so they can split. Each chunk carries its counter into the new owner. The executor stops after 24 global ticks. Omit `24` to run until you press Enter or close standard input.

**`demo`** runs a bounded scenario. A task scheduled before a merge and split must reach its new owner with its original delay intact.

**`status`** independently listens on `127.0.0.1:25565` until Ctrl+C. Add that address to a Minecraft server list to check the status response and latency. Use `status 25566` to choose another port. It reports zero slots and declines login.

## Verify and continue

- `scripts/check-rustolia.sh` runs the inventory checks, formatting, Clippy, native tests and both runtime demos. It needs Python 3.9+, Git, rustfmt and Clippy.
- `scripts/check-rustolia.sh --java` also applies the Java patches, checks the assembled source inventory and runs the Java comparisons, restart scenario, plugin JAR and JVM interface probes. Use a Git checkout with author details configured, JDK 25 on `PATH` or in `JAVA_HOME`, and network access on the first build. This check rebuilds the ignored Java source trees. The JVM probe targets Linux and macOS.
- `cargo run --locked --release --example dispatch` measures scheduling delay across dense, sparse and repeatedly merging regions with 2, 16 and 128 initial owners. [Runtime notes](PORTING-REFERENCE.md#running-the-region-executor) explain the measurements.
- See the [porting plan](PORTING.md), [release gates](PORTING-REFERENCE.md#release-gates), [source inventory](parity/inventory/README.md) and [test evidence](parity/inventory/evidence.json). The full Java test suite is separate and has a [known baseline failure](PORTING-REFERENCE.md#reference-test-discrepancy).

The original Canvas project and build instructions follow. Its JAR and Gradle commands run the Java reference.

---

![title](./canvas_title.png)

[![License: GPL-3.0](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)  
[![GitHub stars](https://img.shields.io/github/stars/CraftCanvasMC/Canvas)](https://github.com/CraftCanvasMC/Canvas)  
[![GitHub forks](https://img.shields.io/github/forks/CraftCanvasMC/Canvas)](https://github.com/CraftCanvasMC/Canvas)  

CanvasMC is a fork of Folia introducing numerous fixes to region threading to improve stability, whilst also adding
various performance enhancements to the dedicated server

---
[![bStats Graph Data](https://bstats.org/signatures/server-implementation/Canvas.svg)](https://bstats.org/plugin/server-implementation/Canvas)
---

## Why Canvas?

- ### Improved server stability
  - SpottedLeaf authored Folia, and his code is no doubt absolutely incredible, however there are still a lot of
    unresolved bugs and issues still in Folia. Canvas comes packaged with over **80** fixes to region threading to try
    and fix these issues, and has plans to upstream its patches to Folia. At the time of writing, some of these patches
    are already in the process of being upstreamed in open PRs.
- ### Numerous optimizations
  - Canvas is not only focused on trying to complete and stabilize region threading. Canvas also comes with numerous
    performance enhancements to help ensure your server not only is stable, but also smooth and fast at high player
    counts
- ### Extensive configuration
  - Canvas has a wide array of customization and performance options you can tweak to your liking. The default
    configurations provided by Canvas are aimed for **Vanilla compatibility first** and performance **second.**
- ### Faster updates
  - While Canvas is a fork of Folia, Canvas upstreams from Paper, meaning we can update the region threading patch on
    our own without having to rely on Folia for an update first. This allows us to even update to newer Minecraft
    versions before Folia even starts updating
- ### Spark region profiling
  - Canvas includes a modified version of the Spark profiler allowing you to profile specific regions rather than the
    whole server with Spark, replacing the Folia profiler provided in LeafPile.
- ### Knowledgeable team
  - Our development team is comprised of skilled developers, dedicating hundreds of hours of our personal time and
    effort working on Canvas and other projects under our organization

## What does Canvas upstream from?

Canvas is a bit of an odd fork in the sense of where we upstream from. Yes, technically we are a Folia fork, given our
patches are infact based on Folia. However, we bundle the Folia patches in our own repository, allowing us to upstream
from **Paper**, making us sort of a mix of a Folia fork and a Paper fork. We are unsure which one we technically would
classify as, so we just call ourselves a Folia fork since that's just easier to understand.

---

## Getting Started

### Downloading & Running

1. Download the latest server JAR from the **Downloads** page on [canvasmc.io](https://canvasmc.io/downloads/canvas).  
2. Launch using Java (Java 25+ required) with your preferred arguments and configuration.

### Building from Source

**Requirements:**

- Java 25
- Git (configured with name/email)

**Common build commands:**

```bash
./gradlew applyAllPatches # Applies all patches to construct the Canvas source
./gradlew createPaperclipJar # Creates the paperclip jar
./gradlew runDevServer # Starts a development server locally
```

## Documentation & Resources

* **Official Documentation**: [https://docs.canvasmc.io](https://docs.canvasmc.io)
* **Community & Support**: Join the Canvas [Discord](https://canvasmc.io/discord)
* **Issue Tracker / Contributing**: Use this GitHub repo for reporting bugs, proposing features, and submitting
                                    pull requests

---

## Contributing

We welcome many forms of contributions:

* Code (bug fixes, features)
* Documentation improvements
* Testing & bug reporting
* Community help & support
* Donations to help support the developers

See the [Canvas Contributing Guide](https://docs.canvasmc.io/canvas/developers/contributing/canvas/) for more detail.

---

## Compatibility & Notes

* Canvas is a fork of **Folia** and is *not* a drop-in replacement for Purpur, Paper, or other non-Folia forks. It's
  intended primarily for environments already using Folia or Folia-based forks. If you need help migrating from Folia or
  from other non-Folia forks, please reach out in our discord and we will be happy to help
* The project adheres strictly to Folia’s threading and safety rules and does *not* permit bypassing them. While yes,
  this is the bare minimum, we say this as to showcase our intent for wanting to try not to permit potentially unsafe
  actions being executed in the server, say via a plugin not marked as supporting Folia for example. If you require
  this for your own use, you are advised to please search for another fork of Folia or fork the repository yourself and
  make the necessary changes you require

---

## Licenses and Acknowledgements

Canvas' license inherits from its upstream project sources. As such, Canvas is licensed under [GNU General Public
License V3](https://github.com/CraftCanvasMC/Canvas/blob/main/LICENSE) along with the patches authored by the CanvasMC
team unless stated otherwise within the patch itself.

Canvas incorporates patches inspired by or derived from other Minecraft projects (e.g. **Lithium**, **Leaf**,
**Luminol**, etc) alongside our own patch sets. Canvas includes a full set of licenses from these sources available in
the `/canvas-server/src/main/resources/META-INF/licenses/` directory of our repository.

Canvas is also dedicated to trying to showcase our contributors in our software. From a "Contributor" role on our
Discord to being mentioned by name inside our own software in our version command, we at CanvasMC are always trying to
make an effort to showcase our community and contributors since frankly, Canvas would not be what it is without them.

---

## Donating

You can donate to support Canvas' work by donating [here](https://ko-fi.com/dueris)
