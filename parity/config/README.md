# Canvas configuration and runtime behavior

The pinned Canvas YAML schema contains **136 settings**. The Rust loader
reads all 63 server settings and all 73 world settings. A source review
found **63 server settings and 69 world settings** that Rust or its JVM
plugin host reads in at least one runtime path. The four remaining settings
control client or local particle behavior.
The 132 settings with runtime consumers include one redundant check.
Both Java and Rust already exclude sprinting critical hits before the
extra sprint guard. These counts measure configuration wiring only.

- [Server settings](#server-settings) apply to `config/canvas-server.yml`.
- [World settings](#world-settings) come from `config/canvas-worlds.yml`.
  The [Rust loader](../../src/config.rs) also resolves a sparse
  `canvas-patch.yml` via `for_dimension`. The [dedicated launcher](../../src/console.rs)
  applies this patch at startup. The labs read only the base files.
- [Acceptance checks](#reading-the-tables) describe behavior to compare
  with the setting changed on both servers. Some have partial tests.

## Reproduce the loader comparison

With JDK 25 and Cargo available, run from the repository root.

```sh
./gradlew applyAllPatches
cargo test --locked --test config --test config_parity -- --include-ignored
cargo test --locked --lib scoreboard -- --include-ignored
cargo test --locked --lib maps::tests
```

[ConfigTrace.java](ConfigTrace.java) runs the assembled Canvas provider
and validators on disposable files. It uses a mocked level for world
initialization and omits global side effects such as deleting old logs.
[The comparison](../../tests/config_parity.rs) checks which stage rejected
a file and recursively compares every effective value at successful
stages. [Native tests](../../tests/config.rs) count scalar fields and lists
as individual settings and cover patch inheritance, preservation of source
text and normalized export. Rust leaves administrator files unchanged.
Canvas can update them at startup. Unusual YAML coercions, aliases and
custom tags still need comparison.

## Reading the tables

Each key links to one representative Java use at the [pinned revision](../../PORTING.md#target-and-scope).
Generated Java links require applying the patches locally. Dots separate
nested YAML keys. **Runtime** links to a Rust or JVM host consumer. **Parsed** means
the value is available to Rust but the corresponding runtime action
remains open. A fixed default that happens to match Canvas does not count
as a consumer. For each proposed check, compare an ordinary case and one
that exercises the option. Some Java checks deliberately produce the same
result under both settings.

### Existing checks and limits

| Area | Existing checks and remaining limits |
| --- | --- |
| Tick rate and brand | [Configured launch](../../src/play.rs) selects both settings. [Overload tests](../region_bars/#overload-diagnostics) cover exact warning thresholds and sprint timing. Status responses and scheduling policy need separate checks. |
| Region bars | [Java formatting cases](../region_bars/) check progress and titles. Two clients exercise placement and saved preferences. The Linux memory display uses resident process memory. |
| Locator | [Waypoint tests](../waypoint/) check 22 packets and five suppressed changes. Tick sampling uses an independent random stream. |
| Fluids | [Owner tests](../fluids/) check all three post-processing modes in seeded terrain. A Java trace compares 169,362 filtering decisions. |
| Network | The [tracker](../tracking/) compares dropped item and XP orb velocity filtering. The [player list](../playerlist/) checks latency delivery with and without buckets. [Keepalive](../keepalive/) and [configuration](../configuration/) compare both challenge paths. Login latency estimates carry into play. Pending challenges are cleared at handoff. The [melee checks](../combat/) exercise all four knockback flush and velocity filter combinations. Disabling chat reporting changes the status and login flags. Signed command packets are checked and then handled as unsigned commands in that mode. Authenticated chat verification remains open. |
| Containers | [Barrels](../barrels/) exercise all six sizes. [Ender Chests](../ender_chest/) compare permission precedence and hidden slots. Grants require a permission provider. [Imported profiles](../../src/play/roster/ender.rs) preserve inaccessible slots on save. |
| Ground entities | [Orb tests](../../tests/experience_parity.rs) cover both fast and ordinary awards. A [native timing test](../../tests/drops.rs) covers the item merge wait. The death velocity factor now affects spawned items. Seeded velocity comparison remains open. |
| Autosave | The dedicated host supports the real-time interval and separate switches for time, weather, game rules, maps, scoreboards, stopwatches, [boss events](../bossbar/), [command storage](../console/#command-storage) and players. With player autosaves disabled, coupled ground and chunk checkpoints wait while players are active. [Explicit saves and shutdown](../../src/play.rs#L669) still include all stores. The fallback player timer is 30 seconds. |
| Maps | [MapStore](../../src/maps.rs) saves dirty maps and the global ID index under `data/minecraft/maps`. Checkpoints evict clean maps after an unused interval when no viewer retains them. [Native tests](../../src/maps/tests.rs) cover orphaned IDs, saved pixels and copied-world isolation. Plugin map renderers and UUID-only dimension fallback remain open. |
| Scoreboards | [Existing objectives](../../src/play/time/scoreboard.rs) track player health including absorption, food, air, armor, total XP, level, accepted deaths, player and total kills and team color criteria. The [host comparison](../../src/play/game/life/scoreboard.rs) checks both autosave settings, manual save, shutdown and reload against [Canvas score records](../level/ScoreboardTrace.java). Copied worlds seed the outer save without changing the source. The [packet comparison](../../src/play/game/scoreboard.rs) checks visible scores, shared display slots, updates and rejoining. A [team comparison](../../src/play/game/scoreboard/team_comparison.rs) checks membership and option packets, saved data and rejoining. Automatic display names, additional criteria and objective commands remain open. |
| Stopwatches | The [host test](../../tests/stopwatches.rs#L42) calls the periodic save path with both values of `autosave.autosave-stopwatches`. By default each checkpoint saves elapsed milliseconds for running timers even without a new command. Disabling the switch leaves the previous file intact. The test also checks manual save, shutdown, reload and removal of the last ID. The [Java comparison](../commands/README.md#stopwatches) covers the saved data and command results separately. |
| Blocks | [Chest access](../../tests/play_parity.rs) covers blocked lids. [Bookshelf layouts](../../tests/enchanting_parity.rs) require the enchanting snapshot. [Redstone](../redstone/) exercises disabled signals on supported circuits. |
| Suffocation | [Player hazards](../../src/play/game/hazards.rs) conditionally check the eye position. The [socket test](../../tests/play_parity.rs) covers ordinary damage. Direct comparison of optimized timing is still open. |
| Combat | The [settings test](../../src/play.rs#L647) checks selected YAML values. [Melee attacks](../../src/play/game/attack.rs) apply the charge, critical hit and mace settings to supported mobs. [A sword attack test](../../src/play/game/attack/sweep_tests.rs) checks secondary targets across a chunk boundary and Canvas suppression of damage and effects. Player versus player combat and plugin edits remain open. |
| Tracking and particles | The [player metadata test](../../src/play/game/tracking.rs#L288) checks that each matching effect masks the fire flag without changing burn time. Disabling player tracking keeps tab entries. [Landing dust](../../src/play/world/mobs/landing.rs) covers supported mobs. MC-30391 covers chickens. Blazes and withers are outside the current mob set. |
| Collisions | [Mob pushes](../../src/mobs/push.rs) apply to living mobs in ticking chunks within one region and skip climbers. Player pushes, cramming and cross-region interactions remain open. |
| Spawner defaults | [Newly placed spawners](../../src/chunk/spawner.rs#L214) store six numeric settings in their block entity. Assign a supported mob with a spawn egg. [Generated monster rooms](../../src/terrain/structure/mod.rs#L39) use the vanilla defaults. Changing YAML leaves saved values intact. |
| Spawner limits | [Activation](../../src/play/world/mobs/spawner.rs#L31) requires the `spawner_blocks_work` game rule and an eligible player. Spawn count and nearby limit must both be positive even when the nearby check is disabled. The collision switch controls mob pushes. Spawn obstruction checks still apply. [Custom spawn data and weighted spawn lists](../../src/chunk/spawner.rs) remain unsupported. |
| Farmland | With always-moist enabled, [direct placement](../../src/play/world/farming/soil.rs#L59) starts at moisture 7. A [hoe](../../src/play/world/farming/soil.rs#L142) creates dry farmland that hydrates on the next random tick. Irrigation includes waterlogged blocks. Soil at an unloaded boundary waits to dry if a neighbor might contain water. Trampling and fall damage have separate checks. |
| Plant growth | The [light override](../../src/play/world/farming/plant.rs#L152) applies to wheat, carrots, potatoes, beetroots and torchflower crops at planting and survival checks. [Random growth](../../src/play/world/farming/crops.rs#L105) still requires brightness 9 for these crops. Cane and cactus use the default three-block height limit. Custom Paper growth heights and Spigot growth modifiers remain open. |
| Leaves and grass | The [vegetation comparison](../../src/play/world/farming/vegetation_comparison.rs#L105) matched [Canvas](../farming/VegetationTrace.java) with both switches off and both on. Each run covered 392 leaf states and 208 seeded grass and mycelium plots, including the next random value after each spread attempt. Java supplied brightness 0 or 15. The exact 8 to 9 boundary remains open. |
| Snow layers | The [melt comparison](../../src/play/world/farming/snow_comparison.rs#L107) matched [Canvas](../farming/SnowTrace.java) on 36 snow and five ice cases per setting. At block light 12, disabling the check preserved snow while ice still melted. The trace compares final blocks and does not verify plugin cancellation. |

The [projectile checks](../combat/#thrown-items) cover ticket renewal, failed
crossings and deferred landings. These controls apply to supported throws
in loaded native regions. The pearl autosave path can persist suspended
flights without a chunk save. It uses the native mob checkpoint and does
not read or write the Java pearl store.

## Server settings

### Regions and chunks

| Key and Canvas source | Rust | Acceptance check |
| --- | --- | --- |
| [`region-scheduler.affinity-scheduler.steal-threshold-millis`](../../canvas-server/src/minecraft/java/io/canvasmc/canvas/threadedregions/SchedulerRegistry.java#L135) | [Runtime](../../src/scheduler/workers/policy.rs#L20) | Compare when an idle AFFINITY worker can steal another worker’s overdue region with zero and nonzero thresholds. |
| [`region-scheduler.affinity-scheduler.run-tasks-buffer-millis`](../../canvas-server/src/minecraft/java/io/canvasmc/canvas/threadedregions/SchedulerRegistry.java#L134) | [Runtime](../../src/scheduler/workers/policy.rs#L22) | Vary the AFFINITY buffer and compare the last intermediate task started before each tick deadline. |
| [`region-scheduler.affinity-scheduler.tick-region-affinity`](../../canvas-server/src/minecraft/java/io/canvasmc/canvas/threadedregions/scheduler/AffinitySchedulerThreadPool.java#L118) | [Runtime](../../src/scheduler/workers/policy.rs#L23) | With Linux pinning enabled, vary CPU lists and compare duplicate filtering, worker assignments and insufficient core errors. |
| [`region-scheduler.affinity-scheduler.enable-affinity-scheduler-cpu-affinity`](../../canvas-server/src/minecraft/java/io/canvasmc/canvas/threadedregions/SchedulerRegistry.java#L137) | [Runtime](../../src/scheduler/workers/policy.rs#L24) | Toggle AFFINITY pinning and compare worker CPU masks on Linux and startup warnings elsewhere. |
| [`region-scheduler.overloaded-log-millis`](../../canvas-server/src/minecraft/java/io/canvasmc/canvas/threadedregions/ScheduledHandleTickState.java#L66) | [Runtime](../../src/scheduler/workers.rs) | Compare global and regional overload warnings just below and exactly at the configured delay beyond one tick. |
| [`region-scheduler.default-tick-rate`](../../canvas-server/src/minecraft/java/io/papermc/paper/threadedregions/TickRegionScheduler.java#L60) | [Runtime](../../src/play.rs#L270) | Start at 10 and 40 TPS and compare the initial global and regional tick intervals. |
| [`region-scheduler.guard-severity`](../../canvas-server/src/main/java/io/canvasmc/canvas/util/TickGuard.java#L48) | [Runtime](../../src/scheduler/workers/guard.rs#L31) | Open a menu from another region and a non-tick thread, comparing warnings and exceptions across all severities. |
| [`region-scheduler.prevent-excessive-velocity-move-out-of-region`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/Entity.java#L1290) | [Runtime](../../src/play/world/mobs/move_guard.rs#L4) | Toggle the guard and compare movement, velocity resets and warnings for 29- and 30-block motions across regions. |
| [`chunk-system.fluid-post-processing-algorithm`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/chunk/LevelChunk.java#L802) | [Runtime](../../src/play/world/liquid/post.rs) | Generate identical water and lava pockets in all three modes and compare fluid ticks and liquid block ticks. |
| [`chunk-system.optimize-treasure-map-locating`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/chunk/ChunkGenerator.java#L241) | [Runtime](../../src/play/world.rs#L719) | Toggle treasure map optimization and compare search rings and destinations when only an inner ring contains a structure. |

### Vanilla fixes

| Key and Canvas source | Rust | Acceptance check |
| --- | --- | --- |
| [`vanilla-fixes.mc261810`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/projectile/FireworkRocketEntity.java#L134) | [Runtime](../../src/play/game/boost.rs#L278) | Compare rocket removal below the void for local, remote and absent entity attachments. |
| [`vanilla-fixes.mc223153`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/Blocks.java#L5927) | [Runtime](../../src/play/world/feedback.rs#L16) | Compare raw copper block sound types across fresh starts, stone by default and copper when enabled. |
| [`vanilla-fixes.mc200418`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/monster/zombie/ZombieVillager.java#L288) | [Runtime](../../src/play/world/mobs/conversion.rs#L194) | Compare whether a baby zombie villager riding a chicken dismounts after curing. |
| [`vanilla-fixes.mc94054`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/ai/navigation/WallClimberNavigation.java#L47) | [Runtime](../../src/play/world/mobs.rs#L1274) | Compare whether a cave spider stops pursuing a fallback destination 0.9 blocks from its center. |
| [`vanilla-fixes.mc245394`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/raid/Raid.java#L564) | [Runtime](../../src/play/world/mobs/sounds.rs#L38) | Compare raid horn packet categories for nearby players, neutral by default and hostile when enabled. |
| [`vanilla-fixes.mc227337`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/projectile/ShulkerBullet.java#L319) | [Runtime](../../src/play/world/mobs/bullets/contact.rs#L85) | Compare hit sounds and two explosion particles after successful and rejected shulker bullet damage. |
| [`vanilla-fixes.mc221257`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/projectile/ShulkerBullet.java#L231) | [Runtime](../../src/play/world/mobs/bullets.rs#L175) | Compare zero versus four bubble requests per underwater shulker bullet tick. Java sends no particle packets here. |
| [`vanilla-fixes.mc206922`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/item/ItemEntity.java#L613) | [Runtime](../../src/play/dimensions.rs#L64) | Compare lightning damage to dropped items at ages eight and nine ticks. |
| [`vanilla-fixes.mc155509`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/animal/fish/Pufferfish.java#L166) | [Runtime](../../src/play/world/mobs/fish/puff.rs#L105) | Compare damage, poison and sting packets when a player touches live and dying puffed pufferfish. |
| [`vanilla-fixes.mc132878`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/decoration/ArmorStand.java#L361) | [Runtime](../../src/play/world/mobs/armor_stands/damage.rs#L201) | Compare ten oak plank particles when explosions or fire destroy armor stands, including cancelled deaths. |
| [`vanilla-fixes.mc121706`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/ai/goal/RangedBowAttackGoal.java#L119) | [Runtime](../../src/play/world/mobs.rs#L1275) | Compare aim pitch toward higher and lower targets while skeletons and illusioners strafe. |
| [`vanilla-fixes.mc119754`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/projectile/FireworkRocketEntity.java#L167) | [Runtime](../../src/play/game/boost.rs#L284) | Compare gliding player velocity after entering spectator mode during an active firework boost. |
| [`vanilla-fixes.mc100991`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/projectile/FishingHook.java#L616) | [Runtime](../../src/play/world/mobs/fishing/pull.rs#L224) | Compare owner attribution in combat history and unchanged health after reeling in a living entity. |
| [`vanilla-fixes.mc30391`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/LivingEntity.java#L425) | [Runtime](../../src/play/world/mobs/landing.rs#L63) | With fall particles enabled, compare landing dust after long falls by a chicken and a cow. |
| [`vanilla-fixes.mc183990`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/Mob.java#L370) | [Runtime](../../src/play/world/mobs/targeting.rs#L158) | Compare target clearing and event reasons after a mob’s target dies, with and without plugin cancellation. |
| [`vanilla-fixes.mc136249`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/LivingEntity.java#L3211) | [Runtime](../../src/play/game/motion/riptide.rs#L103) | Compare underwater velocity with Depth Strider during a Riptide spin and immediately afterward. |

### Network, containers, transfers and chat

| Key and Canvas source | Rust | Acceptance check |
| --- | --- | --- |
| [`networking.filter-velocity-packet`](../../canvas-server/src/minecraft/java/net/minecraft/server/level/ServerEntity.java#L215) | [Runtime](../../src/play/game/tracking/ground.rs#L77) | Compare velocity packets for dropped items and XP orbs with and without simultaneous position updates. |
| [`networking.strip-lore-from-entity-items`](../../canvas-server/src/minecraft/java/net/minecraft/network/syncher/EntityDataSerializers.java#L77) | [Runtime](../../src/play/game/items.rs) | Compare lore in dropped item metadata and verify the picked-up stack retains its original lore. |
| [`networking.alternative-player-list-tick`](../../canvas-server/src/minecraft/java/net/minecraft/server/players/PlayerList.java#L835) | [Runtime](../../src/play/roster/player_list.rs#L132) | Compare latency packet ticks and recipients for players in distinct UUID buckets versus the synchronized 601-tick cycle. |
| [`networking.player-info-send-interval`](../../canvas-server/src/minecraft/java/net/minecraft/server/players/PlayerList.java#L115) | [Runtime](../../src/play/roster/player_list.rs#L133) | Change the interval across restarts and compare latency update spacing with UUID buckets enabled and disabled. |
| [`networking.purpur-alternative-keepalive`](../../canvas-server/src/minecraft/java/net/minecraft/server/network/ServerCommonPacketListenerImpl.java#L108) | [Runtime](../../src/play.rs#L520) | Compare latency and disconnects after reordered, missing and unknown keepalive replies during configuration and play. |
| [`networking.flush-location-while-knockback`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/player/Player.java#L1302) | [Runtime](../../src/play/game/life/strikes.rs) | Compare victim movement and velocity packet order and both channel flushes after player knockback. |
| [`server-mod-name`](../../canvas-server/src/minecraft/java/net/minecraft/server/MinecraftServer.java#L1981) | [Runtime](../../src/play.rs#L390) | Compare the configured brand in configuration payloads and server list responses before and after reload. |
| [`display-world-load-screen-for-cross-region-transfers`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/Entity.java#L5078) | [Runtime](../../src/play/game/controls.rs) | Compare respawn packets and terrain loading screens during cross-region teleports and portal transfers. |
| [`cache-minecraft2-bukkit-entity-type-conversion`](../../paper-server/src/main/java/org/bukkit/craftbukkit/entity/CraftEntityType.java#L23) | [Runtime](../plugins/host/EntityTypeConversion.java) | Compare registry lookup counts and returned Bukkit type identity across repeated conversions of the same entity type. |
| [`tile-entity-snapshot-creation`](../../paper-server/src/main/java/org/bukkit/craftbukkit/block/CraftBlock.java#L311) | [Runtime](../plugins/host/RustWorld.java) | Compare a furnace's default snapshot mode with explicit snapshot and live overrides. Read its timers before and after an owner tick. |
| [`purpur-containers.barrel-rows`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/entity/BarrelBlockEntity.java#L159) | [Runtime](../../src/play/game/containers.rs#L425) | Vary barrel rows from one through six and compare menu type, slot count and saved contents. |
| [`purpur-containers.ender-chest-six-rows`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/EnderChestBlock.java#L86) | [Runtime](../../src/menu.rs#L88) | With permission rows disabled, toggle six rows and compare 27 versus 54 visible Ender Chest slots. |
| [`purpur-containers.ender-chest-permission-rows`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/EnderChestBlock.java#L101) | [Runtime](../../src/menu.rs#L95) | Enable six rows and compare menu sizes with multiple grants, one grant and no grants. |
| [`purpur-containers.ender-chest-persist-hidden-rows`](../../canvas-server/src/minecraft/java/net/minecraft/world/inventory/PlayerEnderChestContainer.java#L66) | [Runtime](../../src/menu.rs#L112) | Restrict six rows to one, save and rejoin with full access. Compare hidden Ender Chest items. |
| [`blacklist-non-player-entities-from-entering-nether-portals`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/NetherPortalBlock.java#L120) | [Runtime](../../src/play/world/mobs/portal.rs#L129) | Compare entry events and Nether transfers for players and mobs crossing the same portal. |
| [`blacklist-non-player-entities-from-entering-end-portals`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/EndPortalBlock.java#L65) | [Runtime](../../src/play/world/mobs/portal.rs#L128) | Compare entry events and End transfers for players and mobs entering an active End portal. |
| [`blacklist-non-player-entities-from-entering-gateway-portals`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/EndGatewayBlock.java#L91) | [Runtime](../../src/play/world/mobs/portal/contact.rs#L194) | Compare gateway entry events, teleportation and cooldown activation for players and mobs. |
| [`chat.disable-chat-reporting`](../../canvas-server/src/minecraft/java/net/minecraft/server/network/ServerCommonPacketListenerImpl.java#L344) | [Runtime](../../src/play/game/chat.rs) | Compare secure chat status, signature handling and whether recipients receive player chat or decorated system messages. |
| [`chat.disable-chat-verification-order`](../../canvas-server/src/minecraft/java/net/minecraft/network/chat/SignedMessageChain.java#L52) | [Runtime](../../src/play/game/chat.rs#L38) | Send valid signed messages with decreasing timestamps and compare rejection, chain continuity and subsequent signature validation. |

### Logging, commands, locator bar and autosave

| Key and Canvas source | Rust | Acceptance check |
| --- | --- | --- |
| [`logs.enable-log-cleaner`](../../canvas-server/src/main/java/io/canvasmc/canvas/GlobalConfiguration.java#L215) | [Runtime](../../src/config/log_cleaner.rs#L20) | Toggle cleanup and compare old log removal at startup versus reload, including protection for latest.log. |
| [`logs.cleaner-time-span`](../../canvas-server/src/main/java/io/canvasmc/canvas/GlobalConfiguration.java#L222) | [Runtime](../../src/config/log_cleaner.rs#L44) | Change retention from days to weeks and compare files kept on either side of the modification cutoff. |
| [`logs.log-ender-pearl-rewrite-actions`](../../canvas-server/src/minecraft/java/io/canvasmc/canvas/threadedregions/world/entities/EnderPearls.java#L116) | [Runtime](../../src/play/world/mobs/pearl_log.rs) | Toggle logging and compare successful pearl save and respawn messages across disconnect and reconnect. |
| [`enchant-command.uncap-max-level`](../../canvas-server/src/minecraft/java/net/minecraft/server/commands/EnchantCommand.java#L79) | [Runtime](../../src/enchantments/command.rs) | Compare enchant command results above the normal maximum, at level 255 and at level 256. |
| [`enchant-command.allow-enchants-on-unsupported-items`](../../canvas-server/src/minecraft/java/net/minecraft/server/commands/EnchantCommand.java#L92) | [Runtime](../../src/enchantments/command.rs) | Try enchanting plain stone with Efficiency and compare command feedback and the held stack. |
| [`enchant-command.allow-enchanting-with-incompatible-enchants`](../../canvas-server/src/minecraft/java/net/minecraft/server/commands/EnchantCommand.java#L93) | [Runtime](../../src/enchantments/command.rs) | Apply Silk Touch to a Fortune pickaxe and compare command feedback and resulting enchantments. |
| [`disable-locator-bar-in-all-worlds`](../../canvas-server/src/minecraft/java/io/canvasmc/canvas/threadedregions/world/waypoints/RegionizedWaypointManager.java#L68) | [Runtime](../../src/play/game/tracking/locator.rs) | Compare waypoint packets between nearby players across worlds with each locator bar game rule setting. |
| [`autosave.autosave-frequency`](../../canvas-server/src/minecraft/java/io/papermc/paper/threadedregions/RegionizedServer.java#L348) | [Runtime](../../src/console.rs#L162) | Set short and zero periods and compare global and staggered per-world autosave times against elapsed real time. |
| [`autosave.autosave-scoreboards`](../../canvas-server/src/minecraft/java/io/papermc/paper/threadedregions/RegionizedServer.java#L385) | [Runtime](../../src/play/time.rs#L194) | Compare `data/minecraft/scoreboard.dat` after a player death and a periodic checkpoint with each setting. |
| [`autosave.autosave-stopwatches`](../../canvas-server/src/minecraft/java/io/papermc/paper/threadedregions/RegionizedServer.java#L388) | [Runtime](../../src/play/time.rs#L190) | Compare elapsed milliseconds in `data/minecraft/stopwatches.dat` after periodic saves, `save-all` and shutdown with each setting. |
| [`autosave.autosave-pearls`](../../canvas-server/src/minecraft/java/io/papermc/paper/threadedregions/RegionizedServer.java#L394) | [Runtime](../../src/play/autosave.rs) | Disconnect with an ender pearl in flight and compare its stored record after global autosave with each setting. |
| [`autosave.autosave-custom-boss-events`](../../canvas-server/src/minecraft/java/io/papermc/paper/threadedregions/RegionizedServer.java#L399) | [Runtime](../../src/play/time.rs) | Change a custom boss bar and compare saved event data after global autosave with each setting. |
| [`autosave.autosave-time`](../../canvas-server/src/minecraft/java/io/papermc/paper/threadedregions/RegionizedServer.java#L404) | [Runtime](../../src/play/time.rs#L184) | Toggle time autosaving and compare persisted clock values under both shared and independent world clocks. |
| [`autosave.autosave-maps`](../../canvas-server/src/minecraft/java/io/papermc/paper/threadedregions/RegionizedServer.java#L378) | [Runtime](../../src/play/autosave.rs#L15) | Toggle map autosaving and compare map pixels, ID index writes and eviction of unused maps. |
| [`autosave.autosave-command-storage`](../../canvas-server/src/minecraft/java/io/papermc/paper/threadedregions/RegionizedServer.java#L409) | [Runtime](../../src/play/autosave.rs) | Toggle command storage autosaving and compare changed NBT in two namespaces after the global save interval. |
| [`autosave.autosave-weather`](../../canvas-server/src/minecraft/java/io/papermc/paper/threadedregions/RegionizedServer.java#L462) | [Runtime](../../src/play/time.rs#L187) | Start a storm and compare persisted weather flags and timers after world autosave with each setting. |
| [`autosave.autosave-gamerules`](../../canvas-server/src/minecraft/java/io/papermc/paper/threadedregions/RegionizedServer.java#L469) | [Runtime](../../src/play/time.rs#L181) | Toggle game rule autosaving and compare a modified rule in each world’s saved data before shutdown. |
| [`autosave.autosave-players`](../../canvas-server/src/minecraft/java/net/minecraft/server/MinecraftServer.java#L1674) | [Runtime](../../src/play/autosave.rs#L13) | Toggle player autosaving and compare local player file writes at Paper’s configured interval and per-tick limit. |

## World settings

### Region bars and visuals

| Key and Canvas source | Rust | Acceptance check |
| --- | --- | --- |
| [`region-bars.enable-tps-bar`](../../canvas-server/src/main/java/io/canvasmc/canvas/world/RegionizedTpsBar.java#L30) | [Runtime](../../src/play/game/region_bars.rs) | Toggle the world setting and compare once-per-second TPS bar updates for players who opted in. |
| [`region-bars.tps-bar-format`](../../canvas-server/src/main/java/io/canvasmc/canvas/world/RegionizedTpsBar.java#L52) | [Runtime](../../src/play/game/region_bars.rs) | Change the format and compare displayed TPS, MSPT, utilization and local player count with fixed metrics. |
| [`region-bars.enable-ram-bar`](../../canvas-server/src/main/java/io/canvasmc/canvas/world/RegionizedRamBar.java#L26) | [Runtime](../../src/play/game/region_bars.rs) | Toggle the world setting and compare once-per-second RAM bar updates for players who opted in. |
| [`region-bars.ram-bar-format`](../../canvas-server/src/main/java/io/canvasmc/canvas/world/RegionizedRamBar.java#L48) | [Runtime](../../src/play/game/region_bars.rs) | Reorder memory placeholders and compare displayed used and maximum MiB, percentage and formatting. |
| [`visuals.hide-flames-on-entities-with-fire-resistance`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/Entity.java#L1025) | [Runtime](../../src/play/game/tracking.rs#L40) | Compare a burning player's fire flag before and after Fire Resistance expires while fire ticks remain positive. |
| [`visuals.hide-flames-on-entities-with-invisibility`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/Entity.java#L1026) | [Runtime](../../src/play/game/tracking.rs#L42) | Compare a burning player's fire flag with Invisibility active, after expiry and in spectator mode. |
| [`visuals.particles.disable-sprint-particles`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/Entity.java#L987) | Parsed | Compare sprint particle attempts and random draws on stone since server addParticle sends no packets. |
| [`visuals.particles.disable-fall-particles`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/LivingEntity.java#L441) | [Runtime](../../src/play/world/mobs/landing.rs#L62) | Compare block dust packets and unchanged fall damage when a cow lands on stone after a long fall. |
| [`visuals.particles.disable-death-particles`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/LivingEntity.java#L2804) | Parsed | Compare death event 60 packets which should stay unchanged because Java gates only local particle handling. |
| [`visuals.particles.disable-effect-particles`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/LivingEntity.java#L1028) | Parsed | Compare synchronized potion particle metadata which should stay unchanged because Java checks this option only on clients. |
| [`visuals.particles.disable-water-splash-particles`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/Entity.java#L2365) | Parsed | Compare water entry random draws and unchanged splash sounds since server addParticle sends no packets. |
| [`visuals.particles.disable-bubble-column-particles`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/Entity.java#L4105) | [Runtime](../../src/play/world/farming/bubble.rs#L95) | Compare splash and bubble packets above a bubble column while confirming vertical motion stays unchanged. |
| [`visuals.particles.disable-new-combat-particles`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/player/Player.java#L1219) | [Runtime](../../src/play/game/attack.rs#L260) | Compare damage indicator packets when a player strike costs a mob exactly two or more than two health points. |
| [`visuals.dont-track-players-in-entity-tracking`](../../canvas-server/src/minecraft/java/net/minecraft/server/level/ChunkMap.java#L1413) | [Runtime](../../src/play/game/tracking.rs#L228) | Compare nearby player spawn, movement and equipment packets. Verify that tab entries and mob tracking remain active. |

### Crystals, light and farming

| Key and Canvas source | Rust | Acceptance check |
| --- | --- | --- |
| [`chain-end-crystal-explosions`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/ServerExplosion.java#L513) | [Runtime](../../src/play/world/mobs/crystals.rs#L205) | Compare queued secondary explosions and ExplosionPrimeEvent ordering when one explosion hits adjacent end crystals. |
| [`disable-snow-light-checks`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/SnowLayerBlock.java#L99) | [Runtime](../../src/play/world/farming/snow.rs#L40) | Compare snow layer melting and BlockFadeEvent during random ticks at block light 11 and 12. |
| [`disable-grass-light-checks`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/SpreadingSnowyBlock.java#L77) | [Runtime](../../src/play/world/farming/grass.rs#L101) | Compare seeded grass and mycelium spread onto uncovered dirt at brightness 8 and 9 above the source. |
| [`farming.farmland-always-moist`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/FarmlandBlock.java#L103) | [Runtime](../../src/play/world/farming/soil.rs#L116) | Compare direct placement and tilling before and after random ticks without nearby water or rain. |
| [`farming.disable-leaf-decay`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/LeavesBlock.java#L65) | [Runtime](../../src/play/world/farming/leaves.rs#L141) | Compare [scheduled distance updates](../../src/play/world/farming/leaves.rs#L123) and random decay of nonpersistent leaves after removing nearby logs. |
| [`farming.crops-ignore-light-check`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/CropBlock.java#L160) | [Runtime](../../src/play/world/farming/plant.rs#L152) | Compare wheat planting and survival at brightness 7 while verifying growth still requires brightness 9. |
| [`farming.disable-farmland-trampling`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/FarmlandBlock.java#L117) | [Runtime](../../src/play/world/farming/trample.rs#L11) | Compare soil conversion and fall damage outside spawn protection. Repeat with a mob and mob griefing disabled. |
| [`farming.sugar-cane-bonemealable`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/SugarCaneBlock.java#L117) | [Runtime](../../src/play/world/farming/crops.rs#L264) | Apply bone meal to the bottom segment. Compare consumption, top growth, headroom and height limits. |
| [`farming.nether-wart-bonemealable`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/NetherWartBlock.java#L71) | [Runtime](../../src/play/world/farming/crops.rs#L285) | Compare bone meal consumption and wart age gains of one to three capped at age three. |

### Entities

| Key and Canvas source | Rust | Acceptance check |
| --- | --- | --- |
| [`entities.fast-orbs`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/ExperienceOrb.java#L398) | [Runtime](../../src/play/world/ground/xp.rs#L293) | Compare consecutive orb pickups and cooldowns of two ticks by default and zero when enabled. |
| [`entities.item-entities.item-entities-immune-to-explosions`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/item/ItemEntity.java#L328) | [Runtime](../../src/play/world/ground/wind.rs) | Compare dropped cobblestone stack health and survival after identical explosion damage. |
| [`entities.item-entities.item-entities-immune-to-lightning`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/item/ItemEntity.java#L329) | [Runtime](../../src/play/world/ground/data.rs#L124) | Compare dropped cobblestone stack health immediately after lightning damage, before any subsequent fire damage. |
| [`entities.item-entities.item-entity-velocity-on-death-factor`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/LivingEntity.java#L4274) | [Runtime](../../src/play/world/ground.rs#L275) | Compare all three initial velocity components of seeded death drops at factors zero, one and two. |
| [`entities.item-entities.item-entities-wait-two-seconds-for-merge-check-always`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/item/ItemEntity.java#L202) | [Runtime](../../src/drops/motion.rs#L370) | Compare merge attempts when moving items cross block boundaries on ticks two and forty. |
| [`entities.entity-collision-mode`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/LivingEntity.java#L3860) | [Runtime](../../src/mobs/push.rs#L36) | Compare two overlapping cows with offset centers in all four modes. Only VANILLA should apply horizontal pushes. |
| [`entities.projectiles.max-projectile-chunk-loads-per-tick`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/projectile/Projectile.java#L94) | [Runtime](../../src/play/world/mobs/thrown/loading.rs) | Set the limit to zero and compare first and second unloaded chunk crossings within one region tick. |
| [`entities.projectiles.max-projectile-chunk-loads-per-projectile-before-removal`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/projectile/Projectile.java#L96) | [Runtime](../../src/play/world/mobs/thrown/loading.rs) | Count crossings blocked by the regional limit. Java discards the projectile when blocked attempts exceed its lifetime limit. |
| [`entities.projectiles.load-chunks`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/projectile/Projectile.java#L201) | [Runtime](../../src/play/world/mobs/thrown/loading.rs) | Compare ticket renewal for listed and unlisted player throws. Pearls have their own tickets. Arrows and skeleton shots remain open. |
| [`entities.projectiles.cross-region-redirectable-projectile-deflection`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/projectile/Projectile.java#L546) | [Runtime](../../src/play/world/mobs/thrown/loading.rs#L37) | Compare fireball velocity after an arrow hit with its shooter inside and outside the ticking region. |
| [`entities.ranged-attack-mob-uncertainty-base-value`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/monster/RangedAttackMob.java#L10) | [Runtime](../../src/play/world/mobs/arrows.rs#L160) | Compare seeded skeleton arrow spread across difficulties, including base values that clamp uncertainty to zero. |
| [`entities.villagers.villager-acquire-poi-tasks-load-chunks`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/ai/behavior/VillagerGoalPackages.java#L57) | [Runtime](../../src/play/world/mobs/village/acquire.rs#L49) | Compare POI chunk loads and candidates when villagers search unloaded sections for workstations, beds and bells. |
| [`entities.villagers.reduce-job-site-poi-search-range`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/ai/behavior/VillagerGoalPackages.java#L57) | [Runtime](../../src/play/world/mobs/village/acquire.rs#L26) | Compare potential job site candidates for a villager with one available workstation 16, 17 or 48 blocks east. |
| [`entities.villagers.reduce-home-poi-search-range`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/ai/behavior/VillagerGoalPackages.java#L63) | [Runtime](../../src/play/world/mobs/village/acquire.rs#L25) | Compare home candidates for a villager with one available bed 16, 17 or 48 blocks east. |
| [`entities.villagers.reduce-meeting-point-poi-search-range`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/ai/behavior/VillagerGoalPackages.java#L64) | [Runtime](../../src/play/world/mobs/village/acquire.rs#L27) | Compare meeting point candidates for a villager with one available bell 16, 17 or 48 blocks east. |
| [`entities.experience-orbs-are-fire-resistant`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/ExperienceOrb.java#L120) | [Runtime](../../src/experience/fire.rs) | Compare experience orb health and survival after identical fire damage. |
| [`entities.experience-orbs-immune-to-explosions`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/ExperienceOrb.java#L125) | [Runtime](../../src/play/world/ground/wind.rs) | Compare experience orb health and survival after identical explosion damage. |

### Combat

| Key and Canvas source | Rust | Acceptance check |
| --- | --- | --- |
| [`combat.restore-old-attack-delay-mechanics`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/player/Player.java#L2041) | [Runtime](../../src/play/game/attack.rs#L140) | Strike two fresh mobs one tick apart. Compare attack speed updates and full versus scaled damage. |
| [`combat.imitate-sword-blocking`](../../canvas-server/src/main/java/io/canvasmc/canvas/world/item/SwordItem.java#L54) | [Runtime](../../src/play/game/shield.rs) | Use and release an ordinary sword and compare the temporary blocking component and active hand. |
| [`combat.mace.ignore-fall-distance`](../../canvas-server/src/minecraft/java/net/minecraft/world/item/MaceItem.java#L108) | [Runtime](../../src/play/game/attack.rs#L163) | Compare eligible mace smashes from different heights. Ignoring distance fixes the bonus calculation at one block. |
| [`combat.mace.fall-distance-limit`](../../canvas-server/src/minecraft/java/net/minecraft/world/item/MaceItem.java#L108) | [Runtime](../../src/play/game/attack.rs#L165) | With distance enabled, compare smash and Density bonuses above three blocks with limits of three and minus one. |
| [`combat.disable-sweeping-edge`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/player/Player.java#L1121) | [Runtime](../../src/play/game/attack.rs) | Compare primary and nearby target health after a fully charged stationary sword sweep. |
| [`combat.disable-crits-while-sprinting`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/player/Player.java#L1102) | [Runtime](../../src/play/game/attack.rs#L181) | Compare fully charged falling attacks. Both settings exclude sprinting critical hits in [Java](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/player/Player.java#L1170) and [Rust](../../src/play/game/attack.rs#L107). |
| [`combat.allow-fishing-rods-to-pull-entities`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/projectile/FishingHook.java#L513) | [Runtime](../../src/play/world/mobs/fishing/pull.rs#L207) | Reel in a hooked mob and compare its velocity, rod durability and reel event. |
| [`combat.critical-hit-multiplier`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/player/Player.java#L1105) | [Runtime](../../src/play/game/attack.rs#L183) | Compare charged falling attacks against a mob at two multipliers. The Sharpness bonus stays outside the multiplier. |
| [`combat.remove-red-death-animation`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/LivingEntity.java#L648) | [Runtime](../../src/play/world/mobs.rs#L279) | Compare event 60 and removal for a tracked mob on its first or twentieth death tick. |
| [`combat.use-legacy-blast-protection`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/ServerExplosion.java#L579) | [Runtime](../../src/play/world/mobs/wind.rs#L263) | Compare explosion knockback with multiple Blast Protection pieces. Legacy scaling uses only the highest level. |
| [`combat.snowball-can-knockback-players`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/projectile/throwableitemprojectile/Snowball.java#L61) | [Runtime](../../src/thrown.rs) | Compare player velocity and motion packets after a snowball hit with zero damage. |
| [`combat.egg-can-knockback-players`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/projectile/throwableitemprojectile/ThrownEgg.java#L65) | [Runtime](../../src/thrown.rs) | Compare player velocity and motion packets after an egg hit with zero damage. |

### Blocks and spawners

| Key and Canvas source | Rust | Acceptance check |
| --- | --- | --- |
| [`blocks.chests-can-open-with-full-block-above`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/ChestBlock.java#L370) | [Runtime](../../src/play/game/containers.rs#L430) | Toggle the lid override and compare opening single and double chests with stone above either half. |
| [`blocks.full-chiseled-book-shelves-count-as-valid-enchant-power-sources`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/EnchantingTableBlock.java#L47) | [Runtime](../../src/play/game/containers.rs#L321) | Compare fixed-seed enchantment offers with full, partially filled and obstructed chiseled bookshelves. |
| [`blocks.spawner.min-spawn-delay`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/BaseSpawner.java#L78) | [Runtime](../../src/terrain/structure/mod.rs#L55) | Compare minimum reset delays for newly placed spawners and confirm saved minimums survive reload. |
| [`blocks.spawner.max-spawn-delay`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/BaseSpawner.java#L87) | [Runtime](../../src/terrain/structure/mod.rs#L56) | With a lower minimum, compare reset delays and verify the upper bound is exclusive. |
| [`blocks.spawner.spawn-count`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/BaseSpawner.java#L96) | [Runtime](../../src/terrain/structure/mod.rs#L77) | Compare spawn attempts per cycle with open space and no nearby mobs. |
| [`blocks.spawner.max-nearby-entities`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/BaseSpawner.java#L105) | [Runtime](../../src/terrain/structure/mod.rs#L65) | Compare spawn success just below and at the configured nearby count of identical mobs. |
| [`blocks.spawner.required-player-range`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/BaseSpawner.java#L114) | [Runtime](../../src/terrain/structure/mod.rs#L80) | Compare countdown ticks with an eligible player just inside and outside the activation range. |
| [`blocks.spawner.spawn-range`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/BaseSpawner.java#L123) | [Runtime](../../src/terrain/structure/mod.rs#L85) | Compare horizontal spawn offsets and the volume searched for nearby mobs. |
| [`blocks.spawner.disable-max-nearby-entities-check`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/BaseSpawner.java#L235) | [Runtime](../../src/play/world/mobs/spawner.rs#L145) | Toggle the check at a positive nearby mob limit and compare spawn success with that limit already reached. |
| [`blocks.spawner.spawned-entities-have-no-collision`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/LivingEntity.java#L4147) | [Runtime](../../src/mobs/push.rs#L47) | Compare pushability of spawner mobs and naturally spawned controls before and after reloading the same entities. |

### Waypoints, advancements, growth, hazards, redstone and sleep

| Key and Canvas source | Rust | Acceptance check |
| --- | --- | --- |
| [`waypoint-update-scale`](../../canvas-server/src/minecraft/java/io/canvasmc/canvas/threadedregions/world/waypoints/RegionizedWaypointManager.java#L59) | [Runtime](../../src/play/game/tracking/locator.rs) | With locator bar enabled, vary scale and compare waypoint scheduling rates at 332 and 500 blocks. |
| [`disable-criterion-trigger`](../../canvas-server/src/minecraft/java/net/minecraft/advancements/triggers/ConsumeItemTrigger.java#L22) | [Runtime](../../src/play/game.rs#L1365) | Eat an apple and compare advancement criterion progress while confirming the item is consumed. |
| [`cactus-check-survival-before-growth`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/block/CactusBlock.java#L76) | [Runtime](../../src/play/world/farming/crops.rs#L219) | Grow an age-15 cactus beside a solid upper neighbor and compare placement, drops, particles and age reset. |
| [`enable-suffocation-optimization`](../../canvas-server/src/minecraft/java/net/minecraft/world/entity/LivingEntity.java#L575) | [Runtime](../../src/play/game/hazards.rs#L174) | Compare suffocation checks and damage ticks inside stone across ten-tick boundaries and recent damage cooldowns. |
| [`redstone.disable-signals`](../../canvas-server/src/minecraft/java/net/minecraft/world/level/SignalGetter.java#L100) | [Runtime](../../src/redstone.rs#L356) | Place a lamp beside a redstone block and compare neighbor signal strength and lamp state. |
| [`sleeping.sleep-skipping-night`](../../canvas-server/src/minecraft/java/net/minecraft/server/level/ServerLevel.java#L1275) | [Runtime](../../src/play/game/beds.rs) | Compare multiplayer action bars at the sleep threshold with default, custom and blank messages. |
| [`sleeping.sleeping-players-percent`](../../canvas-server/src/minecraft/java/net/minecraft/server/level/ServerLevel.java#L1277) | [Runtime](../../src/play/game/beds.rs) | Compare current and required sleeper counts in custom action bars below the threshold and verify blank suppresses them. |
| [`sleeping.sleep-not-possible`](../../canvas-server/src/minecraft/java/net/minecraft/server/level/ServerPlayer.java#L2519) | [Runtime](../../src/play/game/beds.rs) | Set the sleeping percentage above 100 and compare custom and blank action bars on bed entry. |
| [`sleeping.sleep-ignores-nearby-mobs`](../../canvas-server/src/minecraft/java/net/minecraft/server/level/ServerPlayer.java#L2477) | [Runtime](../../src/play/game/beds.rs) | Compare survival bed entry and unsafe rest warnings at night beside a hostile mob with the option toggled. |
| [`sleeping.rain-stops-after-sleep`](../../canvas-server/src/minecraft/java/net/minecraft/server/level/ServerLevel.java#L1454) | [Runtime](../../src/play/time/sleep.rs) | Compare rain state and remaining rain ticks after sleeping through rain with weather advancement enabled. |
| [`sleeping.thunder-stops-after-sleep`](../../canvas-server/src/minecraft/java/net/minecraft/server/level/ServerLevel.java#L1461) | [Runtime](../../src/play/time/sleep.rs) | Compare thunder state and remaining thunder ticks after sleeping through a thunderstorm with weather advancement enabled. |
