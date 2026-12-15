# Loopback play comparison

From the repository root with JDK 25 on `PATH`, run

```sh
./gradlew applyAllPatches
cargo test --locked --test play_parity -- --ignored
```

If the local [vanilla snapshot](../registry/README.md) is missing, the test
generates it first. A Rust server listens on an ephemeral IPv4 loopback port
and writes a new disposable world under Cargo's test directory. A JVM uses
the patched Canvas protocol 777 codecs to join with an offline identity.
It checks the 256-byte compression threshold, server brand, features, known
packs, all synchronized registries, tags, player profile, creative abilities
and spawn teleport. Login restores the selected hotbar slot, permissions,
command tree and difficulty. The client verifies both level snapshots
around the initial player list, including the full clock map, default
border, compass target, weather and region tick rate. The peer builds its registry access from the received
data without substituting client-side packs. Each visit runs in its own
JVM. Gradle reuses compiled peer classes when the source and classpath
are unchanged. [Configuration tests](../configuration/) exercise optional
prompts separately.

The client decodes all 24 sections of each of 25 compressed chunks, checks
plains biomes and light masks, and confirms the initial grass surface.
It breaks the block at (42, 63, 40), selects stone in hotbar slot two
(zero-based), and places it at (42, 64, 41). It checks both block updates
and their sequence acknowledgements. It verifies sky light changes, attempts
to place stone inside its own body and acknowledges a movement correction
after trying to cross into the placed stone. Before disconnecting it moves to
(41.5, 64, 40.5) with yaw 45 and pitch −7.5. A server restart and a second
JVM verify the restored position and rotation, the air and stone from
reloaded chunk sections, one plain stone in hotbar slot two and the matching
selected slot. Unexpected inventory or selection packets fail the exchange.

For each acknowledged block use, the peer verifies that the server sends
the clicked block and its face neighbor before the acknowledgement. This
includes rejected placements. In the circuit tests the peer separates
these two corrections from the edits that propagate to neighbors.

The second case connects two simultaneous offline profiles to a separate
disposable world. Both clients decode all registry entries and tags. Paper's
delayed Bukkit registries can only load once in a JVM, so the second client
checks its entries and tags against the first client's before sharing the
loaded registry access. Both peers receive a spawn teleport and an initial view.
Before either acknowledges, they exchange pings to check that no peer has
appeared. After acknowledgement, each sees the other's tab entry and player
entity. The peers verify the player list and a broadcast message. The first
player breaks a block and both receive the update.

The second sends `/tp 1576.5 64 40.5` and acknowledges the teleport. The
probe checks the new cache center (98, 2), all 25 forgotten coordinates and
the replacement chunk batch. Both players disappear from each other's view
while retaining their tab entries. A remote edit must reach only its author.
Two ping exchanges make the server poll for pending updates between responses
without relying on a sleep. After `/spawn`, the second peer receives the
reverse cache transition and sees the first player's edit in the reloaded
sections. Both entities reappear. Closing the second socket makes the first
peer receive the correct entity and tab removal packets.

A third visit checks a command completion, seed response and relative
coordinates. Placing glowstone updates six chunks. The client checks each
block light nibble across a 31 by 31 slice, replaces the source with stone
and requires every block light mask to clear. It also checks the refusal
of furnace placement when cooking is disabled and acknowledges a relative teleport.

The fourth scenario checks adventure restrictions and spectator movement,
then survival placement, timed mining, tool wear and inventory persistence.
The fifth checks a non-flat, seeded overworld, the obfuscated login seed,
the height of the initial teleport and an edit across a server restart.

Two viewers in the sixth scenario share one 27-slot chest. A stale
shift-click requires a full correction. A second viewer takes half a stack
and disconnects with it on the cursor. A restart verifies six items in
the player's inventory and five still in the chest. The client withdraws
the five, breaks the empty chest, places a new one and checks its contents.
Both viewers check [lid events and nearby sounds](../openers/). Separate
exchanges check the double chest midpoint and a six-row barrel.

The server's patched item stack encoder requires a running MinecraftServer
for its component sanitizer. The peer encodes the unmodified stone stack
using the item and component field codecs and validates it with the complete
serverbound packet decoder before transmission. These checks exercise the
loopback server with real Java codecs. They do not run a graphical
client, start a Java server or compare the full gameplay simulation.

Two more scenarios verify ground items. A stack of 13 diamonds leaves
the player's hand, lands on grass, survives a clean shutdown and returns
to the inventory through pickup after restart. A third login checks for
duplication. With the [loot snapshot](../loot/) loaded, a survival player
mines diamond ore, collects exactly one diamond and rejoins with that
diamond and a pickaxe showing one point of wear.

A [crafting](../crafting/) scenario checks the 2×2 preview and a 3×3
workbench, single and repeated crafts, quick transfer and saved results.
A second scenario places an allium, bowl and mushrooms in the inventory
grid. It checks the dye and stew previews, shift-clicks the result and
rejoins. The restored stack must grant 60 ticks of Fire Resistance in
survival, restore six food points and leave a bowl.

The firework test supplies raw ingredients in creative mode, then opens
the workbench in survival. It crafts multicolor stars with trail and
twinkle, adds two fade colors and crafts a separate lime burst. It checks
both stars in order on rocket stacks with flight durations 2 and 3. A
restart verifies the leftover faded star and both three-rocket stacks
through Java's inventory decoder. This covers crafting and storage only.

The book test starts with blank books and switches to survival. It edits
drafts in both hands and signs the offhand book with revised pages, keeping
one real second between edits. The 2×2 grid produces two first-generation
copies and a second-generation copy. A further attempt must leave both
inputs intact. After restart the client checks the draft, author, title,
literal pages, generation and counts. Only signed books receive an open
packet for the requested hand before the use acknowledgement.

The map test uses the last empty map in the player's hand in survival.
It checks the creation sound and player marker, then surrounds map 0
with eight sheets of paper at a workbench. The preview keeps ID 0 and
requests scaling. Taking it creates map 1 at scale 1 with blank pixels.
The player selects the map to paint it and puts it away before logout.
The test checks both saved centers, scales and pixel checksums across a
restart and compares the restored map packet with the saved colors.

The cartography table visit clones a painted map with a blank map in
survival. Both copies keep ID 0. Locking one with a glass pane creates
map 1 with the original pixels. Scaling the other with paper creates a
blank map 2. The peer checks the screen title, previews, ingredient
counts, result sounds at the table and both maps after restart. The locked
map packet's pixel checksum must match the saved copy on both visits.

An [ominous bottle](../consumption/) in the offhand grants Bad Omen I with
an icon and hidden particles. The peer checks the duration, disposal sound
and remaining stack. After restart it checks the reduced duration and
drinks milk to remove the effect.

The [cauldron scenario](../fluids/) checks eleven exchanges with buckets
and bottles in both hands, including water, lava and powder snow. It
verifies sounds, a refill that leaves the water level unchanged, a drink
interrupted by offhand block use, and the saved inventory and level.

The [vitals](../vitals/) scenario checks a fall, a saturated heal, and lethal
landings at spawn and 96 chunks east. The peer waits for the complete
replacement view before acknowledging each respawn teleport and checks
the last death location on the next login.

The four visits in `dead_login_waits_for_respawn_and_replaces_fallback_and_distant_view`
start with a fatal fall 96 chunks east and a disconnect on the death screen.
The fixture adds a Bukkit XP proposal to the saved profile. The second
visit verifies zero health, active fire resistance, the empty fallback
chunk and all 25 real chunks, then disconnects without requesting respawn.
The third requests respawn before accepting its login teleport. Even a
late acknowledgement for the old position leaves the new view intact.
The fourth verifies a living player at spawn. The save checks cover the
last death location, effect removal and a single award of the queued XP.

The [in-memory respawn test](../../src/play/game/respawn_tests.rs) also
covers a partially overlapping view across negative Z. Run it with the
registry snapshot present, without opening a listener.

```sh
cargo test --locked --lib play::game::respawn_tests -- --ignored
```

It requires the old view to be forgotten, followed by Respawn, destination
state, `LEVEL_CHUNKS_LOAD_START`, cache and simulation distances, spawn
center, position and all 25 destination chunks. It checks a player save
during the acknowledgement wait and rejects a second batch after
confirmation. A separate peer acknowledges the teleport and tries to
move, break and place while loading. Pings delimit each attempt. The
peer then sends the [world-loaded packet](../client_load/) twice and
verifies that edits and movement now succeed.

A separate [food](../consumption/) scenario starts with a hungry
profile, cancels two uses and completes bread and mushroom stew. It checks
both hands, container conversion, rejection at full hunger and saved nutrition.
The seeded terrain scenario also checks for generated ore and vegetation in the section
palettes before and after the edit.

A [blast furnace](../furnace/) starts cooking raw gold, consumes the fuel
and lights its surroundings. After a restart a second connection checks
its timers, waits for completion and takes the ingot. A third login checks
the saved result and one point of experience. The diamond mining scenario
also requires a visible experience orb and checks the persisted point total
against both Java connections.

The copied-workstation test starts with [Java saves](../copy/MachineFixture.java)
of four active machines in one full inline chunk. A loopback client watches
the timers on the disposable copy, takes the blast furnace's gold ingot and
one XP, and withdraws a fire resistance potion. After restart it checks
both transfers, the cleared bottle flag and the iron and cooked beef left
in the furnace and smoker. Java then reloads the copy and checks the recipe
ledgers and private fields. The test compares the original `level.dat` and
region file byte for byte. It covers existing unlocked, unnamed machines.

The region pickup scenario follows a thrown stack through a teleport
96 chunks east and back, checks its removal and reappearance with the
same entity ID, collects it and verifies the saved inventory after restart.
Additional station scenarios exercise the [enchanting table](../enchanting/),
[anvil](../anvil/) and [grindstone](../grindstone/) across disconnects.

## Same-world region transfers

The [teleport handler](../../src/play/game/controls.rs) checks the destination
after plugin redirection. A loaded target within the current region can
use a local teleport. For a transfer with the Canvas load screen option
enabled the server resends the player with retained data, the destination
tick state and [self snapshots](../../src/play/game/transfer.rs). The final
teleport acknowledgement promotes the destination view. This path does
not restart the initial client-ready timer.

The [transfer comparison](../../src/play/game/respawn_tests.rs) checks
ten Java packets across two refreshes, 21 metadata fields per snapshot
and 40 particle encodings. Attributes are compared by key. Previously
materialized attributes after modifier removal, arbitrary plugin scaling
and portals between dimensions remain open. The socket test checks
the protocol sequence. A rendered loading screen needs a graphical client.

## Difficulty and stopwatches

```sh
cargo test --locked --test play_parity -- --ignored canvas_difficulty_ canvas_stopwatch_
```

Both commands require permission level two or higher when operators are
configured. The [Java peer](LocalClient.java) checks successful replies as
translated components. On a command exception, Canvas renders the error
before sending it. The peer checks the resulting empty red component with
one literal child for duplicate values, duplicate IDs and missing IDs.

The difficulty test starts on Easy. A level-two player queries the setting,
completes `/difficulty h` and switches to Hard. A guest cannot set difficulty
but receives the same unlocked update as the player. Packet 10 reaches the
player before the success message. With `send_command_feedback` off, changing
to Normal still updates both peers and repeating the command still reports
failure. A new JVM checks Normal at login and by query after the server
restarts. This covers one [Overworld](../../src/difficulty.rs). The socket
check leaves locked and hardcore levels untested. The server does not
broadcast these command replies to other operators.

The stopwatch test creates `minecraft:lap` and `probe:lap`, checks identifier
completion and compares elapsed milliseconds across a restart. A negative
query scale still displays the unscaled seconds. The peer restarts one
watch, compares its age to the other, removes both and checks that empty
suggestions produce no packet. [Saved watches](../../src/stopwatches.rs)
count server uptime and resume from `data/minecraft/stopwatches.dat`.
Offline time does not accrue. The socket exposes no numeric command result.

## Player displays

The [locator bar](../waypoint/) tracks visible peers. Operators can change
[custom boss bars](../bossbar/) or choose where their [region bars](../region_bars/)
appear. The client scenarios check marker changes, saved audiences, placement
and a lower-level permission grant.

## Visible scoreboard

The [live edits test](../scoreboard/) checks commands, score resets and a
team sidebar across a restart. The initial display test separately loads [Canvas's saved fixture](../level/ScoreboardPackets.java).
The Java peer checks five objective definitions, six display slots and
per-score name and number overrides between the command tree and the
initial teleport. Both players see the second player's saved health change
from 17 to 20, along with food and zero XP. On restart, one player checks
both sets of scores. Hidden objectives and duplicate updates fail the test.

The team test starts with an empty board. A guest cannot create a team.
A level-two player creates two teams, sets a color and moves the guest
between them. Both peers check the two packets Canvas sends on creation
and the single join it sends on transfer. After restart both clients
receive the saved membership and color before the first teleport. The
test checks that leaving changes the member list without sending a leave
packet, and removing a team reaches both clients. The players use survival
mode with peer entity tracking disabled to isolate chat. A lethal fall
still shows the victim's death screen in both visits. The guest sees the
announcement on another team with `hideForOwnTeam`, then receives no
announcement while unteamed with `hideForOtherTeams`.

## Redstone

The peer places dust, toggles a cross into a dot and builds a T spanning
the chunk boundary at X 47–48. It checks the wire shapes, a floor lever,
power levels 15, 14 and 13, and the order of wire and receiver updates
before the interaction acknowledgement. A second JVM reads the powered
circuit from the saved chunk sections. It switches off the lever, replaces
it with a stone button and checks the lamp delay and copper bulb latch.
It verifies both bulb sounds, both lever pitches and the automatic
button release. The lever sends a click to the initiator. A button
press excludes the initiator who already predicted the sound.

The peer samples game time around the four-tick lamp delay and the
20-tick button pulse followed by that delay. The lower bounds allow a
one-tick offset between the region and global clocks. A separate world
with signals disabled still allows switching and shaping while the wires
and receivers stay unpowered. Removing support drops dust or a lever.
The [Java block comparison](../redstone/RedstoneTrace.java) checks
block behavior separately from these packet exchanges.

A separate peer mounts a lever, a standing torch and an east-facing wall
torch on the same stone block. It checks that both torches invert after
the lever acknowledgement, that the wall torch drives the lamp and that
removing the support drops a redstone torch item. The
[torch comparison](../redstone/TorchTrace.java) uses the patched Java
block methods with a controlled region clock, mock level and event
responses. It checks all four wall orientations and standing torches,
the two-tick request, pending ticks, binary vetoes, the 60-tick burnout
window, event 1502 and the 160-tick restart, including a still-powered
support at restart.

Two visits exercise a repeater placed on an already powered line across
X 47–48. The first cycles through every delay. The second reloads the
powered circuit at maximum delay and checks the update order after
switching the lever off. It measures the combined repeater and lamp delay
against the global clock, allowing one tick of skew.

Another pair of visits uses commands to change a water cauldron from
level three to two, then to one after a restart. The adjacent comparator
drives dust across the chunk boundary. The test checks mode changes,
the stored analog output, propagation to a lamp, and signal removal when
the comparator breaks. The side input is zero. The [block comparison](../redstone/)
tests subtraction with nonzero side inputs separately.

## Player combat

[The two-player checks](../combat/) cover hits with PvP and friendly fire
disabled, knockback delivery, kill scores, shields, axe cooldowns and
Canvas sword blocking. The plugin host runs its own two-player scenario.

## Throwing items

The [loopback fixture](../../tests/play_parity.rs) sends actual use packets with
a second player present for snowballs, eggs, potions and ender pearls. Each
player has an independent tracker. The experience bottle case uses one client.

- `canvas_snowballs_and_eggs` checks consumption in Survival and retained
  items in Creative, pairing and impact removal on both connections.
- `canvas_ender_pearl` sends an immediate retry. It checks both acknowledgements,
  one launch, the cooldown, the owner's teleport and damage, and the observer's
  unchanged health after saving.
- `canvas_splash_swiftness` checks 3,600 and 3,240 ticks on direct and nearby
  players. `canvas_lingering_swiftness` checks 900 ticks on both, then uses a
  third login to check the saved cloud's identity and smaller radius.
- `canvas_experience_bottle` compares orb pickups with progress, the saved XP
  total and the change in the throwing hand.

See [flight checks](../combat/#thrown-items) for commands and the limits of
the owner and tracking models.

## Living mobs

Run the two-visit [client scenarios](../../tests/play_parity.rs) with JDK 25.

```sh
cargo test --locked --test play_parity canvas_spawn_egg_summon_attack_and_mob_identity_survive_restart -- --ignored --exact
cargo test --locked --test play_parity canvas_sheep_dye_shearing_and_cow_milking_survive_restart -- --ignored --exact
cargo test --locked --test play_parity canvas_spawner_egg_updates_and_block_entity_tags_survive_restart -- --ignored --exact
```

The first visit places a pig with a spawn egg, waits for a sword to charge,
summons a chicken and attacks it. The peer decodes pairing, position, health,
attack source IDs, sound, death, raw chicken, XP, removal and the pig's UUID.
A second JVM reconnects after a restart and checks the pig's identity.
This exercises Java codecs against the Rust simulation. Java AI decisions
and exact loot random sequences still need separate comparisons.

The second scenario uses a sheep egg, red dye, shears and an offhand
bucket in survival. It checks both wool metadata changes, the player's
swing, the shear sound, one to three red wool drops and tool wear. After
milking a summoned cow, the client rejoins and checks the sheep's UUID,
red sheared coat and player inventory. [GardenGuard](../plugins/) also
cancels a bucket fill and changes the result of another one.

The [interaction handler](../../src/play/world/mobs/husbandry.rs) checks
the live bounding box on the region owner. It publishes the wool drops
and sheared state under the same checkpoint lock. Inventory saves are
separate. Sheep select a color from the biome at spawn. Unsupported
species can change later random draws in mixed groups.
[Grazing](../../src/play/world/mobs/grazing.rs) regrows wool with either
setting of `mob_griefing`. Only the enabled setting lets a sheep remove a
plant or turn grass blocks into dirt. Shear and dye events and the exact
sequence of shearing loot remain open.

[Farm animals](../animals/) can breed and mature. A three-visit client
scenario checks a calf across feeding, a golden dandelion age lock,
reconnection and unlocking. The [sweep test](../../src/play/game/attack/sweep_tests.rs)
checks secondary damage against mobs in two neighboring chunks.

The [region owner](../../src/play/world/mobs.rs) ticks twelve mob types
in entity-ticking chunks. These are cows, pigs, sheep, chickens, witches,
cats, zombies, spiders, skeletons, slimes, endermites and silverfish.
Player commands require an editable position within the current view.
Default spawn eggs work on blocks. Custom eggs and copied Java worlds are
outside this path. Zombies, spiders and skeletons can pursue and strike
vulnerable players. Navigation uses a bounded search over loaded blocks.
Spiders can climb and leap. Skeletons currently use melee attacks and
lack bows and ranged attacks. Species-specific goals, combat modifiers
and plugin callbacks remain partial.

Slimes use sizes 1, 2 and 4. Supported summons, eggs and spawners
select a size with the current difficulty. Oozing can add medium
slimes on death. Larger slimes split on removal in loaded owned
chunks. Natural slime spawns and complete pathfinding remain open.
The [equipment checks](../../src/play/game/inventory/equip.rs) cover
30 items and the binding restriction. The armor client exercises
creative use without consumption, identical equipment, survival swaps
from both hands, menu state, sound, armor values and saved stacks.

The world stores living residents, active potion effects, unresolved thrown items, lingering clouds, consumed hut requests and animal
generation history in `rustolia.mobs.dat`. Session entity IDs can change
after restart. The file is private to the Rust server. Flat worlds and
the `terrain` preview support manual spawning. Only newly generated
dedicated Overworld chunks attempt seeded animal groups. The Java game rule
`spawn_mobs` controls this generation pass. A chunk is marked even if the
pass produces no supported animal. The world keeps a separate marker for
[swamp huts](../terrain/#swamp-huts).

## Mob spawners

[Monster rooms](../terrain/#monster-rooms) generate zombie, spider and
skeleton spawners. An ordinary spawner placed by hand or with `/setblock`
starts empty. Use a supported spawn egg to set its mob without resetting
the countdown. Survival consumes one egg and creative retains it. The
`spawner_blocks_work` game rule controls activation and egg edits independently
of `spawn_mobs`. Breaking a spawner with a pickaxe awards
[15–43 XP](../loot/#differential-scope) and no item, even with Silk Touch.

The [owner](../../src/play/world/mobs/spawner.rs) counts down while a
non-spectator player is in range, including creative players. Defaults are
20 ticks before the first attempt, a 16-block activation radius, four
attempts per wave and a nearby limit of six of the same type. A blocked
room retries at zero. A successful wave or a nearby limit reached on a
valid candidate resets the timer to 200–799 ticks by default. New placements
read the six integer settings under `blocks.spawner`. Current settings for
`disable-max-nearby-entities-check` and `spawned-entities-have-no-collision`
control the nearby check and mob pushing respectively.

All three socket scenarios above passed. The spawner case checks a creative
main-hand egg and a survival offhand egg, the disabled-rule message and
slot correction, and the cow and pig display tags after restart. The tags
retain both Paper delay bounds of 40,000 and 50,000 ticks.

With the registry snapshot available, run the focused checks with
`cargo test --locked --lib -- spawner sheep_grazing --include-ignored`.
Seven checks passed covering player eligibility, game rules, pause and
restart, blocked positions and the nearby limit, light after edits,
spawner data validation and sheep grazing. The [placement test](../../src/play/world/tests/spawners.rs)
also verified that retargeting preserves a live countdown, stale eggs
cannot overwrite a later edit and the Canvas bypass allows a second pig
when the configured nearby limit is one.

A separate JDK 25 client visited three generated rooms in fresh seed-zero
dedicated worlds on easy difficulty. Each world ran twice. The client saw
one level event 2004 and entity event 20 per mob, and one block event
with parameters (1, 0) per wave. On restart all six UUIDs returned without
replaying those events. Each initial chunk packet matched the saved delay.
These are observations from that run. Spawn counts and delays vary.

| Room position (X, Y, Z) | First wave | Saved and reloaded delay in ticks |
| --- | --- | ---: |
| (68, 68, -93) | 1 zombie | 641 |
| (69, -32, -91) | 2 spiders | 498 |
| (111, -42, -101) | 3 skeletons | 241 |

Live edits and ticking require [ordinary native records](../../src/chunk/spawner.rs)
with an empty weighted list. Custom entity NBT, weighted spawn potentials,
trial spawners, plugin spawner events and modified spawn rules remain outside
this coverage. The client probes verify packet decoding and persistence.
Exact Java spawn random sequences and AI decisions remain unverified.

## Farming

In a native world, till grass or dirt with a hoe and plant wheat, carrots,
potatoes, beetroot or torchflowers on the farmland. Use soul sand for nether
wart, sand beside water for sugar cane and open sand for cactus. Under
`farming` in `config/canvas-worlds.yml` or `world/canvas-patch.yml`,
`sugar-cane-bonemealable` and `nether-wart-bonemealable` enable bone meal
for those plants. Cactus grows by random ticks. `crops-ignore-light-check`
relaxes survival checks, but ordinary crop growth still needs brightness 9.
Leave room for melons and pumpkins beside their stems. Sweet berries grow
on grass or dirt. Pick a bush at age two or three to return it to age one.
Holding bone meal at age two fertilizes the bush instead.

With the registry snapshot and JDK 25 available, run

```sh
cargo test --locked --lib -- farming farm_reload --include-ignored
cargo test --locked --test play_parity canvas_survival_tilling_offhand_planting_and_bone_meal_survive_restart -- --ignored --exact
cargo test --locked --test play_parity canvas_berry_harvest_and_both_fruit_stems -- --ignored --exact
```

The [Java comparison](../farming/) matched 2,520 paired growth and bone
meal trials and 80 soil transitions. The [seeded test](../../src/play/world/farming/crops.rs)
covers eight crops, including wheat spacing, zero-growth beetroot
bone meal, torchflower maturation and blocked cactus growth. The
[socket test](LocalClient.java) sets `random_tick_speed` to zero, tills
grass in survival, plants wheat offhand and uses bone meal to reach age 7.
It checks hoe wear, stack counts, event 1505, block corrections and
acknowledgements, then reloads the crop and inventory after restart.
The second client scenario plants both types of stem and a sweet berry
bush. After two bone meal uses, it checks the harvest sound, the age
reset and a drop of one or two berries. A [reload test](../../src/play/world/tests/farm_reload.rs)
checks orphaned stems, unsupported mature wheat and covered farmland
even with random ticks disabled.

Additional release probes used a Java client and disposable worlds.

- With `random_tick_speed` raised from 0 to 4096, wheat advanced through
  every age from 0 to 7. Water at X 46 hydrated farmland at X 42 to
  moisture 7. Bare soil at X 41 dried to dirt. With `farmland-always-moist`
  enabled, both plots reached moisture 7 without water. All four sampled
  blocks in each save matched the chunk packets after restart.
- With `mob_griefing` off, a survival player fell from Y 68 to 63.9375
  and took one point of damage. Trampling turned farmland into dirt and
  lifted the player by 1/16 block. With `disable-farmland-trampling`
  enabled the same fall left the soil and landing height unchanged.
  Neither run repeated the correction over 31 grounded movement packets.
  Both restored the soil and player height after restart.
- A melon and pumpkin grew across X 47 and 48 in opposite directions.
  The client visited both chunks to activate growth. Each stem remained
  attached after restart. Breaking the fruit returned both stems to age
  seven, which survived another restart. A [seeded check](../../src/play/world/farming/stems.rs)
  also exercises cross-chunk fruit placement with bone meal.

Random ticks currently run only in entity-ticking chunks. In the stationary
probe the next chunk's stem stayed at age zero until the player crossed
the boundary. Copied Java worlds, natural crop growth and harvest callbacks,
custom growth rates and exact Java random tick ordering remain open.

## Bamboo

The `bamboo` and `bambooSaved` visits turn off random ticks, plant shoots
on grass and gravel, and use a side click for the second planting. A
survival player stacks the first column and fertilizes the second with
off-hand bone meal. The Java client checks both columns and both remaining
stacks after restart.

The [Java comparison](../farming/#bamboo) covers natural growth and
support rules. A [separate owner check](../../src/play/world/farming/bamboo/support.rs)
breaks a sapling immediately and resumes a two-stage stalk collapse
after reload, checking the drops and observer pulse. The
[plugin host](../plugins/) distinguishes a cancelled spread from a
cancelled fertilization.

## Saplings

```sh
cargo test --locked --test play_parity -- --ignored canvas_birch_sapling_ canvas_pale_oak_saplings_ canvas_jungle_saplings_
```

Oak, birch, spruce, acacia, cherry and jungle can grow singly. Dark oak and
pale oak require a two-by-two square. Spruce and jungle squares can grow
giant trees. The [Java growth trace](../farming/#sapling-growth) checks the
resulting blocks and next random draw on open and obstructed sites.

The [socket scenarios](../../tests/play_parity.rs) disable random ticks,
plant in survival and apply bone meal through both stages. The peer checks
stack counts, bone meal particles and block corrections. A birch at X 47
spans two chunks. The peer waits for scheduled leaf-distance updates and
checks both halves of the crown again after restart.

Pale oak and jungle each start with four saplings spanning X and Z 47–48.
Only the southeast sapling receives bone meal. It reaches stage one while
the other three remain at stage zero. Across a server restart the client
compares the remaining inventory, every log and leaf position, and each
jungle vine's attachment direction. The comparison ignores transient leaf
distances. Rust checks the dirt and trunk bases in all four saved chunks.
These visits exercise sapling growth on flat ground. The pale oak grower
omits the moss and creaking hearts found in Java terrain generation.

The [owner test](../../src/play/world/tests/sapling_save.rs) grows a birch
at X 511, Z 511. A busy diagonal chunk prevents partial placement. Once it
is free, the committed tree survives reopening all four Anvil files.
Large tree edits are [batched for each viewer](../../src/play/world/watchers.rs).
The network still sends individual block updates.

Growth callbacks expose the original chunks and an ordered proposal.
Listeners may remove or reorder entries and edit state at existing locations.
Natural growth fires the structure event for a captured tree. Player
fertilization with block changes also fires the fertilize event and carries
over any structure veto. The [plugin client](../plugins/) checks both
cancellation and edited wheat growth on a live connection.

## Fire

Use flint and steel on netherrack for ordinary fire, or use a fire charge
on soul soil for soul fire. To hold ordinary fire at its original age,
set `/gamerule fire_spread_radius_around_player 0` in a disposable world.
The [Java peer](LocalClient.java) checks flint wear, offhand charge count,
sound and corrections, a blocked retry and the saved result.

```sh
cargo test --locked --test play_parity -- --ignored canvas_flint_and_offhand_
```

[Scheduled fire](../../src/play/world/tests/fire_schedule.rs) shares the
block tick queue with leaves and redstone. It keeps its remaining delay
over restart even at random tick speed zero. It requests the next tick
before checking spread permission and survival. A stale request drains once.
[Lava ignition](../farming/#lava-ignition) uses random ticks and the same
player radius rule. The [fire comparison](../farming/#fire-placement-and-spread) covers a sparse
Overworld. Portal creation, campfire block entities and TNT priming remain open.

## Vegetation and snow

Grass and mycelium can spread to dirt or fade under cover. Grass, mycelium
and podzol update their snowy appearance. Natural leaves track the distance
to a log through adjacent leaves. Each distance update goes through the
[scheduled block queue](../redstone/). A distance of seven permits decay on
a random tick. Hand-placed leaves persist. The [reload test](../../src/play/world/tests/leaf_schedule.rs)
removes a log across the X 47–48 seam and saves the scheduled request with
one tick remaining. The reloaded owner processes it once.

Snow stacks on suitable surfaces. In a cold biome an exposed water source
can freeze even in clear weather. Snowfall respects
`max_snow_accumulation_height`. Nearby block light can melt snow and ice.
See the [Java comparisons](../farming/) for thresholds, coverage and settings.

With JDK 25 and the [registry snapshot](../registry/), run the Java clients
and focused region checks from the repository root.

```sh
cargo test --locked --test play_parity -- --ignored canvas_leaf_distance_ canvas_player_snow_
cargo test --locked --lib -- --include-ignored farming leaf_schedule snow
```

The [client](LocalClient.java) checks natural and placed leaves after log
removal, the difference between stone and glass above grass, snow stacking,
loss of support and water after melting ice. It reconnects after restart.
Separate disposable release runs also checked two settings combinations
and a controlled cold biome.

- With random ticks stopped, adding and removing a log changed a leaf's
  distance from seven to one and back. At speed 8192 the leaf decayed.
  With `farming.disable-leaf-decay` enabled it stayed at seven throughout.
  With `disable-grass-light-checks` enabled grass also spread to dirt below
  16 layers of stone. All eight sampled cells matched after restart in
  each configuration.
- One flat chunk used a snowy plains biome palette. Clear weather froze an
  exposed source while a lit source stayed liquid. During precipitation a
  cap of zero prevented snow and a cap of three allowed layers one through
  three. A manually placed layer beside glowstone survived with
  `disable-snow-light-checks`. All 768 sampled blocks at Y 63–65 matched
  on restart. This run controlled the biome and did not measure the rate
  of snowfall or test world generation.

[Formation checks](../../src/play/world/farming/frost.rs) exercise vetoes
and edited proposals on the owner. Snow growth above an existing layer
lifts overlapping bodies before the plugin decision. A veto can leave the
lift in effect. [Session checks](../../src/play/game/life/farmland.rs)
reject stale corrections after a player has moved away and returned.
The [JVM event probe](../plugins/) is separate from these client sessions.

## Looms and banners

```sh
cargo test --locked --test play_parity -- --ignored canvas_loom_ canvas_patterned_banner_
cargo test --locked --test loom_parity --test crafting_parity --test fluids_cauldron -- --ignored
```

In one [client scenario](../../tests/play_parity.rs) the player places a
north-facing loom, switches to survival, moves a white banner and blue dye
into it and chooses a rhombus from the synchronized tags. The client checks
the menu title, selection, preview, payment, result slot and one sound at
the loom. A restart restores the station and patterned banner. A second
scenario sends a three-layer banner through the creative item codec, then
washes it in survival. Two layers and two levels of water remain after
restart.

The [loom comparison](../loom/) checks pattern order and templates.
[Crafting](../crafting/) covers duplication and shield decoration.
[Washing](../fluids/#cauldron-containers) covers stacked items, both hands
and inventory overflow. Creative imports accept up to 4,096 layers using
registry references. Inline patterns, arbitrary component removals, banner
block placement and plugin overrides of the loom result remain open.
