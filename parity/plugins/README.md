# Optional Folia plugin host and boundary probes

Use Linux or macOS with Rust and JDK 25, and a checkout with the project's
Canvas patches applied. Run these from the repository root.

## Launch a local host

Only launch trusted local plugins. Each selected JAR runs with your full
permissions in the JVM and has native access. This is an experimental
loopback host with a partial Bukkit implementation. It does not provide a
sandbox. No plugin is discovered or loaded by the ordinary Rust executable.

```sh
bash parity/plugins/launch.sh --fixture
bash parity/plugins/launch.sh --plugin /absolute/path/Example.jar --plugin /absolute/path/Library.jar
```

Use one command at a time. The first builds and explicitly selects two
API-only JARs from this repository. The second runs only the named local
JARs. The launcher builds the native bridge and the separate Java host
classpath, then runs Java directly. It prints the session directory and
`RUSTOLIA READY 127.0.0.1:<port>`. Connect a matching client to this address.
The flat test world is offline and creative. Type `stop`, close stdin or
press Ctrl+C to exit. Every invocation creates a fresh working directory
under `target/plugin-host/` and leaves the world, logs and plugin data there.
Set `RUSTOLIA_PLUGIN_TMPDIR` to choose another parent directory.
For container settings, set `RUSTOLIA_PLUGIN_CONFIG` to a working
directory containing `config/canvas-server.yml`. The launcher validates
the Canvas configuration and imports `purpur-containers` and
`tile-entity-snapshot-creation`. Unspecified settings use Canvas defaults.
The launcher supplies the native brewing and furnace recipe tables from
`target/registry/brewing.json` and `target/registry/furnace.json`.
It also prepares [block colors](../registry/MapColors.java) in
`target/registry/map_colors.bin` for painting held maps.

[PluginSet](host/PluginSet.java) checks every descriptor before constructing
classes. Supply modern Bukkit `plugin.yml` plugins marked for Folia or Canvas,
with a supported API version and all hard dependencies present. The launcher
rejects duplicate names or aliases, missing dependencies, hard dependency
cycles, Paper bootstrap plugins, separate library loaders, manifest
classpaths and declared library downloads. It orders hard dependencies before
dependents and uses `softdepend` and `loadbefore` as preferences. It keeps
the original plugin bytecode and uses a Bukkit class loader per JAR. The
launcher calls `onLoad` in dependency order and uses the Paper plugin
manager for enable, reverse disable, service and listener removal and
class loader closure.

The host enables `load: STARTUP` plugins while the world list is empty.
It then publishes the one Rust world as `fixture`, calls `WorldInitEvent`
and `WorldLoadEvent`, enables `POSTWORLD` plugins and registers the Bukkit
and CraftBukkit core permissions. `ServerLoadEvent` with type `STARTUP`
precedes the first plugin task callback. Rust has already created the
flat world when these notifications run. Terrain generation hooks,
additional worlds and reload remain outside this sequence.

Each plugin's declared permissions appear just before its enable callback.
A duplicate emits a warning and the first declaration wins. The host
binds a Bukkit `PermissibleBase` to each non-operator login. Plugins can
query grants, explicit settings, effective permissions and subscriptions,
then add and remove untimed attachments. A default grant can return
`true` from `hasPermission` and `false` from `isPermissionSet`. The
launcher does not import `permissions.yml`, change operator status or
apply Bukkit permission checks to native commands.

[PluginLauncher](host/PluginLauncher.java) uses the same live Rust task,
ownership and event adapters as the probes below. The current surface
covers region, global and player scheduling, selected world and block reads,
online player identity, default permissions, join, client load and quit notifications,
and cancellable break and place events. Players become visible on the first
acknowledged teleport. Initial peer tracking begins after join callbacks and
the player's command refresh. The player adapter follows the current login, including
its move to another region. Quit is delivered before player removal, also
when the launcher stops with an active client. Join and quit messages start
empty and are not broadcast. Quit uses the generic disconnected reason.
The player owner dispatches Paper's `PlayerClientLoadedWorldEvent` on the
client's world-loaded packet or on the 60-tick timeout. The event exposes
`isTimeout()` and keeps the same online player identity. A late or duplicate
packet after completion does not trigger a second event.
Completed task handles retain their public state after the native registration
is released. Shutdown joins workers before disabling plugins and releasing
the callback arena.

`Bukkit.getServicesManager()` and `Server.getServicesManager()` share a
[service adapter](host/RustServices.java). Each service class gets its own
[Rust registration list](../jvm/src/services.rs). The native library orders
providers and resolves lookups by opaque integer handles. Java retains the
actual classes, plugin instances, providers and `RegisteredServiceProvider`
records. The adapter applies Java identity and equality rules, returns
immutable snapshots, and dispatches `ServiceRegisterEvent` and
`ServiceUnregisterEvent` through the Paper manager after each mutation
or complete batch removal. Disabling a plugin removes its registrations
and exposes the next provider, if any.

Ender Chest menus use each player's own `EnderItems`. When six rows
and permission rows are enabled, the host checks
`purpur.enderchest.rows.six` down through `.one` on the player's region.
The first grant wins and no match keeps six rows. A failed lookup
prevents the menu from opening. The host supports adding or removing
untimed Bukkit permission attachments. The demo's `/garden rows one two`
grants both permissions, selecting two rows on the next open.
`/garden rows none` clears every row grant.
See the [storage comparison](../ender_chest/README.md) for the
hidden-row save policy.

The [Ender Chest adapter](host/EnderInventory.java) exposes
`Player.getEnderChest()` on the owning region. It includes the holder,
visible size, viewers, active location, detached contents, slot and
search queries. Explicit `setItem`, `setContents`, `setStorageContents`,
`addItem`, `remove`, `removeItem`, `removeItemAnySlot` and `clear` calls
use CraftInventory over a detached copy. A write can clear slots or put
plain stacks in them. Unchanged stacks retain their components. Every
write checks the login, owner, visible size and revision before
committing all slots. Stale or unsupported edits fail. Mutating an
object returned by a getter alone does not update storage.
Open menus receive slot corrections. Quit listeners run after menu
closure and before the final player save.

For a placed brewing stand, furnace, blast furnace or smoker,
[`Block.getState()`](host/RustWorld.java) exposes the corresponding Bukkit
interface with read-only timer fields. Brewing stands report brewing time,
recipe time and fuel. Furnaces report burn time, cooking time, total cooking
time and Paper's cook speed multiplier. As in
[CraftBlock](../../paper-server/src/main/java/org/bukkit/craftbukkit/block/CraftBlock.java),
the default is a live view unless `tile-entity-snapshot-creation` is enabled.
`getState(true)` captures these values, while `getState(false)` reads the
current machine of the same type at that location on each timer query.
These [native reads](../jvm/src/live/machines.rs) require a loaded chunk
on the current owner and a readable block entity. An uncommitted placement
preview has no timers. The host does not expose machine inventories,
state writes, brewing or smelting events, or menu open callbacks.

The JVM host does not expose generated treasure chest inventories or
dispatch their `PlayerInteractEvent`, `BlockLockCheckEvent`,
`LootGenerateEvent` or `InventoryOpenEvent`. On Canvas, denying the
interaction or the lock check prevents the first fill. With Paper's
default refill setting, the chest clears its loot table before
`LootGenerateEvent`. Cancelling that event skips item placement and
consumes the table. Cancelling the later `InventoryOpenEvent` leaves
the generated items in place. Paper's automatic replenishment and
`LootableInventoryReplenishEvent` are also outside the host.

On the optional launcher, `BlockBreakEvent` receives the default
experience from the [native loot tables](../loot/README.md) using the
tool before wear. A veto keeps the block, tool and rewards unchanged.
The listener can suppress items independently of setting the experience
award. Nonpositive awards produce no orbs. The block drops game rule
still gates both items and experience. Unsupported loot tables supply
no default drops. The separate creative editing probe below retains
its original allow-or-cancel callback.

The [live host](host/LiveHost.java) dispatches `BlockRedstoneEvent`
synchronously on the affected block's region owner. A listener sees the
block's state before the proposed change and returns a current via
`setNewCurrent`. Binary changes require the exact proposed value of
0 or 15. A wire can take an intermediate value and can be evaluated
several times during the same propagation. Reads within the event chunk
include prior edits in that chain. The block view is read-only. Both the
block and location overloads of `isOwnedByCurrentRegion` use the native
chunk owner. The event requires no associated player, including on
scheduled lamp ticks.

The [drop adapter](host/BlockDrops.java) calls `BlockDropItemEvent` on
the same owner, including for empty lists. Cancelled breaks and
`setDropItems(false)` skip it. The player sees the replacement block and
a read-only snapshot of the broken state. Pending item views have their
actual ID, UUID, position, velocity, delay and stack. A veto discards
the batch without affecting the block or experience. A listener may
remove items or change a stack to a supported plain item. The adapter
retains the remaining entities' identities and physics. Unsupported
component changes, new entities or duplicates discard the batch. This
route does not cover multi-block capture, editing entity motion or the
player's post-break tool state during this callback. The native edit
commits after listeners return.

Single-item and whole-stack throws from the selected hand invoke
`PlayerDropItemEvent` with a [pending entity](host/GroundItemView.java).
Listeners see the inventory after removal. Cancelling restores the
item and corrects the client slot. A listener may change a plain stack
before the restore or spawn. If an edited refund cannot fit, the
original inventory is restored. [Overflow from a cauldron exchange](../../src/play/game/buckets.rs)
also fires this event. A veto tries to return the result to storage and
leaves the completed exchange intact. Container clicks and death drops
use separate paths.

The [pickup adapter](host/ItemPickup.java) sends the whole stack to
`PlayerAttemptPickupItemEvent`, including when storage is full. When
there is capacity, the legacy `PlayerPickupItemEvent` and then
`EntityPickupItemEvent` see the collectible count. Each veto stops
subsequent events. The two player events can request the collection
animation even when cancelling. Successful pickups use the original
count for the animation and honor a plain replacement stack. The
adapter defaults `getCanPickupItems()` to true. It does not apply
changes to that flag, empty replacements, entity movement, or changes
to the item made during cancelled pickups. The native owner releases
the ground index lock during callbacks and rechecks the original
entity before committing.

The [experience adapter](host/ExperienceEvents.java) fires
`PlayerPickupExperienceEvent` before claiming an orb. A veto leaves
the same orb available to players. Accepted pickups pass through
`PlayerExpCooldownChangeEvent`, `PlayerItemMendEvent` for each proposed
Mending repair and then
`PlayerExpChangeEvent` for any remaining points. A listener can edit
the delay, repair amount or credit. The mend event exposes the original
cost and equipment slot. Native Mending recomputes the cost of an edited
repair and can select the same damaged stack again. A veto stops repairs
and preserves the remaining credit. Negative cooldowns are treated as zero.
Each event receives a detached orb view with UUID, value, stack count,
position, Paper spawn reason and source or trigger UUIDs. Direct edits to
the detached repair stack cancel that repair. Direct orb mutation is
outside this route.

Bukkit `plugin.yml` commands use the real `SimpleCommandMap` and
`PluginCommand`. The [command adapter](host/CommandBridge.java) routes
execution and completion to the current player owner. The host sends a
second command tree after join only if the player can see plugin commands.
Permission checks also run for help, tab completion and execution. Native
names stay reserved, and namespaced plugin aliases allow explicit selection.
Only lower-case ASCII names with digits and `_ . : + -` are advertised.
The server forwards synchronous `sendMessage` replies as plain text,
including Adventure components. `PlayerCommandPreprocessEvent` can veto
or rewrite commands before either native or plugin dispatch. Styled chat,
dynamic Brigadier registration, permission refresh packets and console
commands are outside this route.

The same player owner dispatches `PlayerItemHeldEvent`,
`PlayerGameModeChangeEvent`, `PlayerInputEvent`, `PlayerToggleSneakEvent`,
`PlayerToggleSprintEvent` and `PlayerToggleFlightEvent`. Listeners can
read the previous game mode, raw input, movement and flight flags, pose,
air and freeze ticks. Input changes are notifications. A listener can veto
a sneak toggle without losing the raw shift key. A slot or flight veto
sends the client its previous selection or abilities. The local host
supports the command and game mode switcher causes for mode changes.

The launcher opts in to the [player snapshots](../../src/play/roster.rs)
used by [PlayerInventoryView](host/PlayerInventoryView.java). Players
can be queried for health, food, saturation, exhaustion, fall distance,
level, experience and enchanting seed. Max health uses the local default
of 20. Each inventory read uses the server stack codec and a detached
`CraftInventoryPlayer` for the requested slots. The player inventory
and equipment interfaces share a read-only view with 36 storage slots,
four armor slots and the off hand. Body and saddle slots are always
empty. The host supports slot and hand getters, contents arrays, iterators
and storage searches. Item copies do not mutate the live inventory.
Unsupported inventory calls throw. A read is capped at 256 KiB.
Snapshots follow the latest completed player update and expire at
disconnect. An in-progress action sees the previous contents. The ordinary
Rust server skips the inventory snapshot and passive refresh by default.

The [life adapter](host/LifeEvents.java) calls the Canvas damage, food
and exhaustion factories with a stubbed `CraftPlayer` and `ServerPlayer`.
The player owner invokes listeners before committing the proposed state.
A vetoed `EntityDamageEvent` leaves the damage cooldown and equipment
unchanged. Listeners can change base and final damage. The Java damage
adapter has no armor or effect modifiers. Block contacts expose their damage
type and cause without the exact block object. A native `mob_attack`
proposal maps to a generic `EntityDamageEvent` with cause `ENTITY_ATTACK`
and damage type `minecraft:mob_attack`. The callback carries no attacker,
so it cannot supply a damager or dispatch `EntityDamageByEntityEvent`.
Explosion attribution is also outside this route.

[Direct player melee](../combat/) supplies both players and the source
IDs. The active owner dispatches pre-attack and cooldown reset listeners
on behalf of the attacker. The target receives damage and death events.
Vetoing the reset preserves charge while allowing damage. The damage
bridge carries critical and sweep flags and the blocking modifier.
Wear listeners can change the amount after Unbreaking or cancel it.
The break notification sees the worn item before removal. Shield
disable and item cooldown listeners can also veto or edit the cooldown.
Arbitrary changes to the event stack remain unsupported.

On fatal damage [DeathEvents](host/DeathEvents.java) dispatches the real
`PlayerDeathEvent` on the victim's owner. Listeners see zero health and the
pre-death inventory. Cancelling the event restores the requested revive
health and skips the death screen, drops and respawn transition. On success
the [Rust death path](../../src/play/game/life/death.rs) applies the edited
drop list and `getItemsToKeep()`. Each retained stack can match a slot
once. Plugins must remove retained items from the drop list to avoid
duplication. Keep-inventory and keep-level decisions are independent of
item and XP drops. The host also handles death-message visibility, a
separate death-screen override, XP drop amount and suppression, and the
level, total and extra points for the next life.

The [native exchange](../jvm/src/commands/death.rs) supports unchanged
stacks with components and plain replacements. It accepts up to 256 KiB
of inputs, 128 entries per returned list and one million dropped XP.
Unsupported stack changes or an invalid reply cancel the death. A full
inventory may leave no room for extra gifts. Open menu contents use
Rust's inventory settlement rules. The dead profile stores current XP and
the [pending Bukkit fields](../player_data/#respawn-experience) separately.
Respawn computes the new level, total, progress and score before the
detached callback. Placement commits those values together with the new
pose. A disconnect on the death screen leaves the proposal pending.
Death text is plain, sound edits do not trigger playback and the local
host has no player loot tables or team visibility rules.

The [respawn bridge](host/PlayerLocations.java) follows Canvas's
region-threaded death route. While
the player is detached, the worker for the proposed spawn calls
`PlayerRespawnAsyncEvent`. A listener can replace the proposed spawn
location. The bridge accepts finite same-world locations within the local
world bounds. Once placement succeeds, the destination's worker calls
`PlayerPostRespawnAsyncEvent`. The post event still contains the original
spawn. Use `event.getPlayer().getLocation()` for the actual position.
Both events report `isAsynchronous() == false`. The first callback does
not own the player. Reserve player operations for the post callback.

Both events use the `DEATH` reason and a regular world spawn. This route
does not cover beds, anchors, End credits or cross-world redirects.
The ordinary Bukkit `PlayerRespawnEvent` and Paper
`PlayerPostRespawnEvent` are absent on this Canvas route.

`EntityRegainHealthEvent` reports the saturated and slow food clocks.
Each heal attempt still fires `EntityExhaustionEvent` with reason
`REGEN`, including after a healing veto. Exhaustion events also cover
local movement, jumping, mining and damage. The host loads ordinary
[consumables](../consumption/ConsumptionDump.java).

At the end of use, the player receives event 9 before the owner dispatches
`PlayerItemConsumeEvent`. A veto resends active effects, the original hand
slot and current health before clearing use flags. A listener can change
the input with `setItem`. The substitute finishes immediately, including
its food, effects and container. A plain non-consumable stays in the hand
without feeding the player. `setReplacement` overrides the final stack
independently. Both edits support plain items and air. Unsupported changes
to components or invalid counts cancel the action. `FoodLevelChangeEvent`
receives the substitute and proposed food value before clamping. A food
veto leaves the item use complete. Food is bounded to 0 through 20 and the
host rejects negative and nonfinite damage, healing or exhaustion.

[PlayerLocations](host/PlayerLocations.java) reads a login's feet, yaw,
pitch, on-ground flag and eye height from a single native snapshot.
Location objects are detached copies. When a valid on-foot move exceeds
1/16 block or 10 degrees since the previous movement event, the player
owner dispatches `PlayerMoveEvent` before publishing the new pose.
The event's origin can differ from `player.getLocation()` after small moves.

Canvas routes `/tp` through `Entity.teleportAsync`. The local host uses
Canvas's `EntityTeleportAsyncEvent` with cause `COMMAND` for `/tp` and its
local `/spawn` command. A vetoed or redirected movement event uses cause
`PLUGIN`. These events run on the origin owner before a transfer, without
an additional Bukkit `PlayerTeleportEvent`. A listener may cancel or
change the destination. Rust checks the resulting coordinates and only
commits a transfer after the client acknowledges it. Coverage excludes
vehicles, passengers, cross-world travel, the synchronous teleport API
and plugin-initiated teleport futures.

`PlayerSwapHandItemsEvent` receives copies of both proposed stacks.
The [item adapter](host/ItemChanges.java) decodes the Rust inventory bytes
with the server's optional stack codec. Unmodified stacks retain their
components. A listener can cancel, clear a hand or supply plain replacement
items. Rust validates both hands before applying either change. A veto
leaves the original stacks and active item use intact.

Using an empty map fires Paper's `PlayerMapFilledEvent` on the player
owner after allocating a map ID and before handing out the result.
`getOriginalItem()` returns a copy of the input before consumption.
In survival the player's inventory already reflects one fewer empty map.
`getCreatedMap()` also returns a copy. Use `setCreatedMap` to apply edits.
The [map adapter](../jvm/src/live/maps.rs) accepts a filled map with the
assigned ID and a valid stack count. It supports a literal custom name
of up to 50 UTF-16 code units, repair cost and valid enchantments.
The event cannot be cancelled. A different ID or item, unsupported
components or an oversized edit leave the new map
unchanged. The two input stacks share an 8192-byte limit and the returned
component patch is limited to 4090 bytes. The callback covers empty-map
use only. The host does not expose a live Bukkit `MapView` or renderers.

The launcher also loads the [target shapes](../targeting/TargetDump.java)
for bucket ray casting. The [bucket adapter](host/BucketEvents.java)
delivers `PlayerBucketFillEvent` or `PlayerBucketEmptyEvent` before the
owner changes the world or inventory. Plugins see the clicked and changed
blocks, hit face, hand, bucket material and proposed result. They can veto
the action or replace the result with a plain item stack or an empty result.
Unknown items, patched replacements, excessive stack sizes and cross-owner
actions are denied. The adapter handles ordinary water and lava
interactions. The launcher does not load a fluid simulation or support
fish capture.

For an adult cow, the [native bucket bridge](../jvm/src/live/buckets.rs)
passes `PlayerBucketFillEvent` the cow's block as both the clicked and
changed block. CraftBukkit maps the absent hit direction to
`BlockFace.SELF`. The event identifies the hand, an empty bucket and one
proposed milk bucket. Cancellation resends the full menu with the
original stacks. This bridge exposes no Bukkit cow object and does not
dispatch `PlayerInteractEntityEvent` or `PlayerInteractAtEntityEvent`.

The [native cauldron bridge](../jvm/src/live/cauldrons.rs) dispatches
[`CauldronLevelChangeEvent`](host/CauldronEvents.java) on the block owner
after bucket approval, or directly for bottles, potions and washes.
`BANNER_WASH` removes the last pattern from one banner. Armor and shulker
box washes have separate reasons. Precipitation sends `NATURAL_FILL` with
no entity. `EXTINGUISH` supplies the player or a detached mob view whose
identity and position are valid only during dispatch. Listeners can cancel
or edit `getNewState()` while the live block retains its old contents.
Rust accepts only empty, lava, water and powder snow cauldron states.

The [environment bridge](../jvm/src/live/environment.rs) calls the
[Java listeners](host/EnvironmentEvents.java) on the affected region.
`LeavesDecayEvent` and `BlockFadeEvent` allow cancellation. Rust ignores
edits to the fade proposal when grass or mycelium turns to dirt or when
snow or ice melts.
`BlockFormEvent` accepts edited proposals for freezing water, new snow
and accumulation, excluding replacements that require block entities.
Adding a layer lifts intersecting entities before dispatch. Cancelling
the layer leaves that movement intact.

The [growth bridge](../jvm/src/live/growth.rs) uses action 34 to send
captured block changes to [GrowthEvents](host/GrowthEvents.java) before
placement. It covers natural tree growth from saplings and supported
player bone meal uses that propose at least one block change. A natural
tree sends `StructureGrowEvent` with no player. A natural change to the
sapling's stage alone sends neither growth event.
The bridge follows [CraftTreeType](../../paper-server/src/main/java/org/bukkit/craftbukkit/CraftTreeType.java)
for `TREE`, `BIG_TREE`, `BIRCH`, `REDWOOD`, `MEGA_REDWOOD`, `MEGA_PINE`,
`ACACIA`, `DARK_OAK`, `PALE_OAK`, `CHERRY`, `SMALL_JUNGLE` and `JUNGLE`.
The pale oak sapling feature is `pale_oak_bonemeal`. Both cherry variants
report `CHERRY`. A single jungle sapling selects `jungle_tree_no_vine`
and reports `SMALL_JUNGLE`. A 2×2 square selects `mega_jungle_tree`
and reports `JUNGLE`, with vines included in the capture.

When a player grows a tree with bone meal, the structure event identifies
that player and sets `isFromBonemeal()`.
`BlockFertilizeEvent` follows with the same mutable list and inherits
the structure event's cancellation. Its listeners can reverse that veto
or cancel an approved tree. A bone meal proposal without a tree, such as
a sapling stage change, sends only `BlockFertilizeEvent`. If an obstruction
prevents a tree from fitting, the restored sapling states are still
available to listeners. A missed growth roll supplies no capture.

World reads in the captured chunks see the original blocks. Listeners
can edit the proposed block data and remove or reorder snapshots. The
bridge returns each retained state's original index in listener order.
It rejects foreign or repeated snapshots, unowned positions and nested
growth callbacks. The capture holds at most 2,048 distinct positions
in 32,788 input bytes. An unchanged list returns `allow`. If an edited
list exceeds 8 KiB in decimal form, the host sends `packed`, a space
and seven hexadecimal digits per retained entry, three for the original
index and four for the state ID. A fully reordered capture fits in
14,343 bytes. Snapshots carry block data only, without a writable block
entity or a live `BlockState.update()` method.

The [fire bridge](../jvm/src/live/fire.rs) uses action 35 to dispatch
[fire events](host/FireEvents.java) with the source and target in scope.
Natural fire sends a cancellable `BlockBurnEvent` before burning a neighbor
or a `BlockIgniteEvent` with cause `SPREAD` before spreading into air.
Both identify the source fire block. If either path would place fire,
`BlockSpreadEvent` can veto or edit the proposed state. A `BlockFadeEvent`
when fire loses support during a shape update also accepts edits. Scheduled
fire removal uses the ordinary fade callback and honors cancellation only.
The bridge rejects replacements requiring a block entity.

Bamboo uses the same `BlockSpreadEvent` callback for each new segment
during natural growth or bone meal use. Its source is the current tip.
A second spread can read the first approved tip before it is published.
Bone meal then sends `BlockFertilizeEvent` with the captured changes, if
any. A spread veto that leaves no changes still consumes one bone meal
in survival. Cancelling fertilization preserves the item and discards
the proposed changes. Both cases keep the bone meal particles and the
usual hand swing when its cooldown permits.

Natural lava ignition uses action 35 kind 6. The host checks that the
source block contains lava and sends `BlockIgniteEvent` with cause `LAVA`.
`getBlock()` identifies the proposed fire position and `getIgnitingBlock()`
identifies the lava. There is no player, entity or editable spread proposal.
Cancelling vetoes that ignition attempt.

Player ignition sends `BlockIgniteEvent` with cause `FLINT_AND_STEEL`
or `FIREBALL` for a fire charge. The clicked block stays in scope, while
`getIgnitingBlock()` returns null and `getIgnitingEntity()` returns the
player. The host checks ownership of both blocks and the player. An
ignition veto stops the sound and subsequent placement callback.
A later placement veto restores the stack after the sound.

During player growth and ignition callbacks, `sendMessage` to the acting
player queues plain system chat even on cancellation. The bridge flattens
Adventure components and reserves room for the event decision. It skips
lines larger than 8 KiB in UTF-8 and messages exceeding the remaining
response budget. The [roster](../../src/play/roster.rs)
addresses one login and skips hidden chat, closed sessions and full
inboxes. Delivery is asynchronous and does not change the listener's
decision.

[RuleBridge](host/RuleBridge.java) checks the 58 enabled rules against the
loaded Java registry. It supports typed Bukkit rule access, legacy string
methods and PvP. Writes require the global owner. The host sends API,
command and game rule screen changes through the Paper manager as
`WorldGameRuleChangeEvent`. An API write has no command sender. Listeners
can cancel, validate or replace the value and request a nested change.
Rust persists the resulting [game rules](../gamerules/README.md) in the
session save. Only implemented gameplay systems act on those values.

The [difficulty callback](../jvm/src/rules.rs) runs on the global tick
thread before an accepted `/difficulty` change. During
[`WorldDifficultyChangeEvent`](../../paper-api/src/main/java/io/papermc/paper/event/world/WorldDifficultyChangeEvent.java),
`World.getDifficulty()` returns the previous value and `event.getDifficulty()`
returns the requested value. Hardcore can force the applied value to Hard.
Queries and requests for the current difficulty send no event. Listeners
cannot veto the change. The command source exposes the player as sender
and executor, with a snapshot of the player's location. Command source
redirection and replies, console location and `World.setDifficulty()`
are unsupported. The plugin launcher's console accepts only `stop`.

[ChatEvents](host/ChatEvents.java) runs on the sender's connection worker,
outside region ownership. It passes an unsigned player message through
`AsyncChatDecorateEvent`, the legacy `AsyncPlayerChatEvent` if registered,
and `AsyncChatEvent`. Listeners can cancel, change the message or renderer,
or choose among online players. A cancelled decoration retains the original
text. Only live player viewers receive output. Rust applies chat visibility
and sends plain system chat packets. The local fallback is `<name> message`.
The host does not authenticate chat, negotiate a signing key, preserve
styles on the wire, filter text through an external service or send chat
to console audiences. Empty messages and messages denied by visibility
are handled before this adapter. The local tick-based chat throttle uses
the configured threshold without operator or Spigot exemptions.

The [native command and chat exchange](../jvm/src/commands.rs) uses numeric
FFM calls for UTF-8 and inventory payloads. No plugin byte buffers or JVM
references cross the boundary. A swap carries at most 8 KiB for both
stacks. Food and consumption payloads have the same limit. Text inputs
use the ordinary packet limit. Output is limited to 1,000 records and
64 KiB per exchange. Only the final packed growth decision may exceed
the 8 KiB record limit.

The host uses Mockito for parts of CraftServer, player and ancillary services.
Unimplemented calls may return defaults or throw. Bytecode remapping,
dynamic loading, async scheduling, plugin messaging, direct
inventory mutation, live block writes and full event coverage are unavailable.
The host denies placements with unsupported held component patches or
support blocks outside the current owner. It does not run a complete Java
game server.

[GardenGuard](fixture/GardenGuard.java) depends on
[Foundation](fixture/Foundation.java). The launcher receives them in reverse
order. The plugin denies each player's first grass break and all dirt
placements. Try a second break or a stone placement to see an accepted
edit. It also vetoes the first fill and pour per login, then grants two
emeralds for a successful water pickup. In survival, try milking a cow
with an empty bucket in the main hand. GardenGuard cancels the attempt.
Move the bucket to the offhand, leave the main hand empty and try again
to receive two honey bottles. The plugin logs global, entity and region
ownership checks.
Try `/garden status`, its alias `/plot status` or `/garden echo hello`.
GardenGuard also declares `stopwatch` and `difficulty` aliases. Use
`/gardenguard:stopwatch echo alias` or `/gardenguard:difficulty echo alias`
to reach the plugin. Both bare labels stay reserved for native commands.
Use `/grants` to see how an attachment changes two child permissions.
Each result lists `hasPermission/isPermissionSet`. The two demo plugins
deliberately declare `foundation.shared` twice to exercise the warning.
Use `/garden inspect` to display equipment, vitals and experience.
The fixture cancels the first fall and reduces subsequent fall damage.
`/garden freefall` allows one unmodified fall. The test-only
`/garden death` cases also allow the next fall through so the death
listener can exercise cancellation and inventory changes.
For the next fatal fall, `/garden respawn default` checks the ordinary
spawn and `/garden respawn redirect` moves the player to (3112.5, 64, 40.5)
with yaw 31.5 and pitch −14.
It vetoes the first natural heal and edits subsequent healing and
exhaustion. It prevents the first use of bread. Eating an apple sets
the food level to 12 and returns a bucket. The fixture command
`/garden taste` enables extra substitutions for this login, including
cookies for carrots and melon slices for stew.
For the first survival diamond ore mined with an iron pickaxe, the
fixture suppresses the diamond and sets the award to seven points.
The next three ores award no experience. The fixture cancels the first
diamond drop, removes the next from the list and doubles the third.
It vetoes the first three collection attempts at successive events.
The fourth changes the two diamonds to three on pickup.
With four coal selected, throw one, then the whole stack, then one again.
The fixture cancels the first two throws, edits the second refund to
three and replaces the final thrown item with two gold nuggets.
The first attempt to collect the orb is cancelled. The next sets a
five-tick pickup delay.
The fixture changes the first Mending repair to two durability points,
cancels the second repair and adds five points to the remaining credit.
Use `/garden inputs` to toggle key reporting and prevent starting a
sneak, sprint or flight. The fixture also redirects `/orchard`, denies
`/seed`, slot nine and spectator mode, adjusts random tick speed and
protects block drops.
Swapping dirt into the main hand is denied. Swapping glass into it
returns gold and clears the other hand.
Use `/garden path` to toggle movement tracing. The fixture vetoes a
move to X 41.5 and redirects one to 42.5. It also rejects a teleport
to X 44.5 and changes one to 45.5.
The private `/gardenadmin` label has no default permission and stays hidden.
Send `seed` to exercise decoration and message edits, `preview` for
viewer-specific rendering, `private` for sender-only delivery or `silence`
to cancel a message.

## Verification

* `cargo test --locked -p rustolia-jvm packed_growth_preserves_order_and_rejects_bad_edits`
  checks a full reversed capture, the action-specific size limit and
  rejection of malformed entries, duplicate indices and extra records.
* `cargo test --locked --test plugin_launcher plugin_startup_and_player_permissions -- --ignored`
  compares startup visibility and four command replies against
  [CraftServer and CraftHumanEntity](host/PermissionReference.java).
  The reference calls the assembled enable passes and supplies world and
  server events in the single-world startup order. The [client](host/PermissionClient.java)
  receives grants over TCP, including an inverted parent and the state
  after removal. Both paths use the same plugin JARs and check that
  `minecraft.command.stopwatch` and `minecraft.command.difficulty` default
  to operators. The JVM fixture
  uses a Bukkit non-operator and the local lab's unrestricted native tree.
* `cargo test --locked --test plugin_launcher -- --ignored` starts the
  fixture launcher and a separate JVM client. It exercises four block
  edits and four ordinary bucket actions. In survival, GardenGuard changes
  a water bucket pour from level three to two, cancels a bottle fill and
  vetoes a second pour before the level event. The test checks event
  order, cauldron sound, slot and block corrections, saved blocks and
  inventory, and quit before disable.
  It rebuilds the received Brigadier tree, tests command suggestions,
  permissions, aliases, usage, help and Unicode replies, then repeats an
  owner check after teleporting 96 chunks. Native `/stopwatch` and
  `/difficulty` appear alongside the qualified GardenGuard aliases.
  The client queries Easy, changes to Normal and restores Easy. It checks
  each difficulty packet, translated feedback and a plugin report of the
  previous, requested and applied values. GardenGuard checks the command
  source and global owner.
  The client checks input ordering and cancellation against network
  metadata, selection and flight corrections,
  both game mode causes, hand swaps including a damaged pickaxe, nested
  rule edits and saved values after shutdown. Movement cases cover the
  distance threshold, wrapped yaw, a cancelled move, edited angles,
  invalid destinations and origin ownership across region transfer.
  Inventory queries cover empty and populated slots, armor and item
  damage. Two survival falls on the new owner check cancellation,
  adjusted health and live fall distance. The test compares 31 packet
  messages and the saved vitals, experience and tool damage with a
  [separate JVM](host/LifeReference.java)
  running the same GardenGuard listeners through the Canvas manager.
  That JVM runs real `FoodData.tick`, `FoodData.eat`, `LivingEntity.heal`
  and `Player.causeFoodExhaustion`. It supplies stubbed server, level
  and player objects, dispatches two fixed fall hits and four item uses
  directly, and registers the listener under Foundation to skip the
  fixture's unrelated startup tasks. It loads no native library.
  [EnvironmentProbe](host/EnvironmentProbe.java) runs in that JVM with
  synthetic callback data and mocked ownership. It exercises Java event
  dispatch for decay, fading, formation, natural filling, player and mob
  extinguishing and banner washing. It bypasses Rust ticks and TCP.
  [FireProbe](host/FireProbe.java) checks all seven action 35 variants,
  including player, fire and lava attribution, vetoes, edited spread and fade
  replies, and rejection of invalid proposals, senders and ownership.
  It calls the Java handlers directly with mocked blocks and a mock player.
  [GrowthProbe](host/GrowthProbe.java) uses that manager to check all twelve
  tree types, player attribution, stage-only fertilization, event order,
  veto propagation and reversal, and rejection of an unowned neighbor.
  It removes the middle entry, edits the two remaining blocks and reverses
  them, then checks the original indices in the Java reply. It also
  checks a jungle vine across a chunk boundary and separately encodes
  2,048 reversed entries. The probe supplies its own captures and bypasses
  the native exchange and world commit.
  A separate JDK 25 capacity check used the [flat tree fixture](../farming/SaplingTrace.java)
  with mega jungle seeds 0–127, alternating the four trigger corners.
  Each tree touched 372–846 distinct positions, including 128–346 vines.
  These counts describe that sample only.
  In the live TCP test `Gardener` uses bone meal twice on age-zero wheat
  at (38, 64, 40) with random ticks paused. GardenGuard vetoes the first
  use, preserving both items and the crop, then changes the second
  proposal from age 2–5 to 7. The client checks the corrections, particles,
  swing and one remaining item. The Rust test checks both proposals and
  the mature crop saved after shutdown. The client also checks listener
  messages after both wheat uses, a cancelled flint and steel interaction
  and an approved fire charge on a candle. Three uses on a bamboo sapling
  check a spread veto, a fertilization veto and an approved segment with
  leaves edited during spread and stage edited during fertilization.
  The client checks particles and swings on both vetoes. Only the first
  veto consumes an item. The Rust test reads back both bamboo segments.
  Random ticks resume after the mining sequence so grass decay cannot
  insert unrelated block packets.
  Before the transfer, the test adds one fresh region with a brewing
  stand and all three furnace types. On the new owner, GardenGuard checks
  machine types, times, fuel, speed and rejection of a fuel write.
  Two ticks later the live burn time must have fallen while the detached
  snapshot retains its original value.
  With three empty maps in survival, Gardener uses two. GardenGuard
  compares the original and held stacks and checks that the event getters
  return detached copies. It removes the first ID and requests a new
  name and count. The host keeps the unedited map. The next edit
  preserves the ID and yields two copies
  named Orchard. The client checks both sounds, slot updates and
  acknowledgements. The test reopens both map records and the inventory.
  GardenGuard's TCP cauldron checks cover bucket and bottle actions.
  The [banner wash client](../play/LocalClient.java#L3298) uses a separate
  Rust server without plugins.
  The [launcher client](host/LauncherClient.java) also summons a cow in
  the second region and sends interactions for both hands. GardenGuard
  checks the matching block positions and `SELF` face. The client checks
  both empty buckets in the full menu after cancellation, then receives
  two honey bottles in the offhand slot. The [Rust test](../../tests/plugin_launcher.rs)
  checks both logged milk proposals and the saved bucket and honey bottles
  after shutdown. This case covers survival veto and replacement. It
  does not exercise creative milking, overflow drops or drinking milk.
  Run this case with
  `cargo test --locked --test plugin_launcher explicit_local_host_uses_folia_dependencies_and_real_tcp -- --ignored`.
  A [dedicated client](host/ConsumeClient.java) compares eight timed uses
  in both hands with [ConsumeReference](host/ConsumeReference.java). The
  reference calls Canvas `ServerPlayer.completeUsingItem` through
  `LivingEntity`, `Consumable` and `FoodData`. It supplies a prepared
  active stack and records packets, slot corrections and health callbacks.
  The level, ownership, hand storage and connection use test doubles.
  The check covers cancellation, food veto, changed input and output,
  empty hands, a non-food substitute, the stew bowl and saved inventory.
  It excludes sounds, particles, advancement triggers and use duration on
  the Java reference side.
  The [redstone client](host/SignalClient.java) builds a lever, wire and
  lamp. GardenGuard vetoes the first lever click, caps wire strength at
  six and vetoes delayed lamp shutoff. The test checks block ownership,
  all 14 event rows, four sets of client block states, lever sounds and
  the saved blocks. The [Java reference](host/SignalReference.java) uses
  the same listener with real Canvas block methods, collecting neighbor
  queue, event factory and plugin manager. The reference substitutes
  grid storage and thread ownership, checks the four-tick request, then
  invokes the scheduled tick directly. It exercises a fixed layout with
  the default wire evaluator.
  Four survival ore breaks check the initial three-to-seven point range,
  tool wear, independent item and XP overrides, pickup identity through
  cancellation, original block-break attribution and the edited cooldown.
  The [award reference](host/AwardReference.java) calls the real diamond
  ore `getExpDrop`, `ExperienceOrb.playerTouch` and
  `CraftEventFactory.handleBlockDropItemEvent`, then
  `ItemEntity.playerTouch` with stubbed world, player and entity
  objects and a real player inventory. It supplies one ordinary diamond per
  eligible break and applies one wear manually. Both paths repair two
  of five damage for one point, veto the second repair and change the
  remaining six points to eleven. The test compares three drop decisions
  and the count reaching `level.addFreshEntity`. It follows the same
  diamond entity through four attempts and compares both collection
  animations, including one during cancellation. The saved profile must
  contain three diamonds, eleven points at level one and a Mending
  pickaxe with six damage after the fourth ore. The reference calls
  `Inventory.removeFromSelected` and `LivingEntity.drop` for three
  throws, with prepared item entities supplied by the probe. Both paths
  restore the single item, refund the edited stack, then spawn two
  gold nuggets while retaining two coal.
  The [Ender Chest client](host/EnderClient.java) opens one block for
  two players, verifies private slot edits, changes player grants while
  online, checks stone and glass lids and confirms that removing the
  block closes its menu. The fixture command `/garden vault` reports
  the visible size and boundary slots. The test runs `/garden vault edit`
  in a one-row menu with slot eight empty, observes a plugin edit on the
  client, and verifies cleanup by the quit listener. Slot 53 survives
  logout with only one visible row.
  The [client-load fixture](host/LoadedClient.java) connects two profiles
  in sequence. The first makes two fatal falls in chunk (98, 2), returning
  to (2, 2) after each death on the same connection. The second login
  and one respawn withhold load confirmation until the plugin observes
  a timeout. The test checks ten observations including the join, damage,
  load and quit owners. Duplicate and late packets must stay silent.
  The [death client](host/DeathClient.java) checks revival to nine health,
  a retained damaged pickaxe, an extra gift, new experience, separate
  screen text and a second death with inventory and XP retention. The
  test reads the saved items and seven-point orb in addition to player
  NBT. [DeathReference](host/DeathReference.java) runs the same listener
  through Canvas `CraftEventFactory.callPlayerDeathEvent` in a separate
  JVM, using a stubbed player, fixed input drops and XP. It checks the
  factory's cancellation and final event values. It does not run a full
  Java death or respawn.
  The [respawn client](host/RespawnClient.java) dies twice in chunk (98, 2).
  It checks the default return to (2, 2), then a plugin redirect to (194, 2).
  The test compares the pre and post event locations with
  [RespawnReference](host/RespawnReference.java), verifies each client load
  comes after the post event, and reads the saved position, rotation, health
  and last death coordinates. The reference invokes Canvas
  `ServerPlayer.respawn` on controlled tick threads with a real
  `ThreadedRegionizer`. It checks the owner, reason, flags, location copies
  and callback order. Chunk loading, player reset, movement, final placement
  and player membership in each region use test doubles.
  The launcher also rejects a local copy of GardenGuard without its
  dependency. A separate [chat client](host/ChatClient.java)
  opens two connections. It exercises unsigned chat, all three visibility
  settings, translated denial messages, decoration, cancellation, custom
  renderers and recipient selection. It compares illegal characters and
  a bad acknowledgment checksum with the assembled Java validators and
  checks both disconnect reasons using the real clientbound codec.
* `cargo test --locked --test plugin_parity -- --ignored` compares the
  Java and Rust scheduling, service registry and event paths in memory.
* `cargo test --locked --test live_plugins -- --ignored` starts the Rust
  loopback game server from a JVM and drives the TCP client twice.

The verification commands build the optional Rust JVM library, generate
missing [registry](../registry/README.md) and target snapshots as needed
and invoke an isolated Gradle task. They use only fixture JARs built
from this repository.
These tests neither boot the Java game server nor accept an EULA. The ordinary
Rust executable does not load a JVM or discover plugins.

## Scheduler comparison

Gradle builds [SchedulingProbe.java](fixture/SchedulingProbe.java) against
the pinned Canvas API and its compile dependencies. The host classpath
excludes the plugin classes. All four scheduler fixture JARs package a real `plugin.yml`.
The compiled Canvas Spigot provider accepts the Folia flag and the Canvas
fallback flag, rejects the unmarked plugin and reports an unsatisfied hard
dependency.

The host loads the same Folia JAR twice in distinct Bukkit
`PluginClassLoader` instances. It registers the plugin with
`PaperPluginManagerImpl`, invokes `onLoad` explicitly, then uses the manager
for enable and self-disable. The test checks plugin identity, resource access
before and after disable, scheduling errors, callback order, tick numbers,
owner checks and final handle states.

* The Java run drives the real `FoliaRegionScheduler`, `RegionizedTaskQueue`
  and `FoliaGlobalRegionScheduler`. The host sets the current region and
  world data on two Canvas `TickThreadRunner` instances and supplies the
  global tick handle to a separate runner. Ownership uses
  `TickThread.isTickThreadFor` and `RegionizedServer.isGlobalTickThread`.
* The Rust run uses [the native bridge](../jvm/src/plugins.rs) and a
  [JDK foreign function adapter](host/RustScheduler.java). Three Rust workers
  dispatch immediate, next-tick, delayed, nested and repeating callbacks.
  The adapter queries `TickWorld::owns` and Rust task handles. Global tasks
  use `TickWorld::schedule_global` with a thread-local marker during the
  native upcall. CraftServer requires the concrete Folia global scheduler
  type, so the adapter subclasses it, overrides every scheduling method and
  fails if its Java `tick()` is called. Numeric callback and owner IDs,
  coordinates and runtime state IDs cross the boundary. Plugin objects stay
  in Java. Worker shutdown precedes release of the shared upcall arena.
* Both runs check that the western owner can schedule a task on the eastern
  owner, which sees the opposite ownership checks. The plugin manager
  cancels the disabled plugin's pending global one-shot and repeating task
  by identity. An unrelated plugin's task still runs. The Rust global path
  always dispatches callbacks selected by its queue, so a Java enabled
  check cannot hide a missed cancellation. The fixture cancels its own
  pending location task in `onDisable`.

## Service comparison

The scheduler comparison also passes [ServiceClient](fixture/ServiceClient.java)
and [ServiceBase](fixture/ServiceBase.java) to the host in reverse dependency
order. Gradle packages each plugin in its own API-only JAR. Only ServiceBase
contains the shared service interfaces. The same two JARs exercise Canvas
`SimpleServicesManager` and the Rust adapter under the actual Paper plugin
manager. No network listener is needed.

The probe compares 39 observations across the region and global owners.
It covers all five priorities, the insertion position chosen by Java binary
search for ties, duplicate registrations, absent lookups, provider identity,
and snapshots by class and by plugin. A registration listener reads its
registration on another thread before returning and removes it reentrantly.
The class-specific removal compares object identity. The provider-wide
overload compares equality across two interfaces. Only the order of that
pair of notifications is normalized because the two class loaders give the
service classes different identity hash codes.

The fixture removes its own registrations, registers two more and disables
itself from a global task. The surviving plugin checks availability during
disable and after cleanup, including fallback selection before the first
removal callback. The host checks the registry again after disabling the
final provider. This is an in-memory comparison with a controlled schedule.
It does not establish ordering between concurrent writers, class-loader
garbage collection, hot reload, or behavior of third-party service plugins.

## Block access

The plugin edits three chunks across two owners. The Java reference uses
the real `CraftWorld.getBlockAt`, `CraftChunk`, `CraftBlock` and `TickThread`
checks. A stub `ServerLevel` stores blocks in Canvas `PalettedContainer`
sections. [RustWorld](host/RustWorld.java) implements selected methods of
`World`, `Chunk` and `Block` with interface proxies. The
[native block bridge](../jvm/src/plugins/blocks.rs) checks `TickWorld::owns`
for every chunk lookup, block read and block write, then accesses the
owner's in-memory `ChunkData`. The test checks independent chunk contents,
the minimum build height, retention across ticks, and mutating a detached
oak log axis before setting it back. After shutdown Rust checks the final
block names and properties through an in-memory NBT round trip.

Expect three Java `TickThread` error logs. The fixture deliberately reads
a western block on the eastern owner and attempts two writes from global
and asynchronous callbacks. Both runtimes must reject those operations.
The host also checks that the native entry points reject access after
worker shutdown.

## Player block events

The host initiates seven synthetic player actions on the western owner.
Both runs construct real Bukkit `BlockPlaceEvent` and `BlockBreakEvent`
objects and dispatch through `PaperPluginManagerImpl`. The child-loaded
[EditRules](fixture/EditRules.java) listener checks the player's permissions.
The host loads the permissions from [plugin.yml](fixture/folia.yml) and
uses Bukkit `PermissibleBase` to grant a parent permission, override one
child, remove the override and revoke the grant.

* `LOWEST` denies missing permissions. A separate `NORMAL` observer sees
  the decision. `HIGH` skips cancelled events and can veto building or
  change break drops and experience. `MONITOR` records the final fields.
* [BlockEvents](host/BlockEvents.java) verifies the action result and the
  stored block after every attempt. The Java reference exposes a temporary
  placement through the stub level. The native path checks ownership,
  exposes the proposed state to same-thread reads and calls back into Java
  without holding the chunk or registration mutex. Rust commits the write
  only if dispatch succeeds, the event is allowed and building is permitted.
  A separate off-owner attempt must fail before reaching listeners. An
  injected native upcall failure must leave the original state intact.
* Disabled listener registration fails before enable and after self-disable.
  The manager removes all six plugin handlers. A final placement and break
  still reach the unrelated observer. Programmatic `Block.setType` calls
  are separate from these player actions.

The test compares 60 observations against a fixed Java expectation and
then compares the Rust trace to the Java trace.

## JVM-hosted loopback game

The separate live test loads [LiveEdits](fixture/LiveEdits.java) through
the same Spigot provider, plugin class loader and manager. It registers
the shared [EditRules](fixture/EditRules.java), two edit observers and two
player lifecycle handlers. [LiveGame](host/LiveGame.java) uses the shared
[LiveHost](host/LiveHost.java) to call the
[native route](../jvm/src/live.rs), which starts a Rust `LocalServer` on
an ephemeral IPv4 loopback port with a new disposable flat save. The
[TCP client](host/LiveClient.java) uses the same
[Canvas packet codecs and login helper](../play/LocalClient.java) as the
play tests.

The client attempts a grass break and an offhand glass placement without
permission. Both must receive their original block and a matching action
acknowledgement. After the host grants the parent permission, the plugin
vetoes dirt through `canBuild`, accepts stone and permits the grass break.
The test compares 18 listener observations including profile name, UUID,
hand, stack count, event fields and current region ownership. The Rust
owner provides the previous state and a read-only snapshot of the target
chunk, with the new state visible to placement listeners. Access from a
different thread must fail. The owner checks the returned decision before
the normal save and update path can commit the action.

The live route uses the same `RustScheduler` and task handles as the
scheduler comparison. The plugin registers a repeating global task on
enable. Its successful break listener queues an immediate region read and
a repeating check for publication. That check runs until the owner sees
air at the broken position, then calls the global scheduler and schedules
a delayed return to the region. Tasks read the owner's published chunks
through `WorldAccess` without loading new chunks. The test checks five
task observations, including a neighboring loaded chunk and denied reads
from the global worker, a distant region and an unloaded chunk.

The test checks `PlayerJoinEvent` and `PlayerClientLoadedWorldEvent`
callbacks on the initial owner and `PlayerQuitEvent` on the destination
owner. All three see the same player through UUID lookup, the online
collection and the event itself.

The [entity fixture](fixture/EntityJourney.java) retains the player's
`EntityScheduler` while the client teleports from chunk (2, 2) to (98, 2).
It uses `execute`, `run`, `runDelayed` and `runAtFixedRate`. The
[native adapter](../jvm/src/plugins/entities.rs) binds the scheduler to
the current connection's entity queue. The same repeating callback runs
on both owners. A delayed callback reads the remote surface, then the
socket closes. Pending callbacks retire on the destination owner, a
cancelled task stays silent and submissions to the retired scheduler
return false or null. The host verifies eleven observations and checks
that the disconnected profile no longer resolves through `PlayerEntities`.

The plugin cancels a pending region task when disabled. The manager
cancels its pending global task. The host verifies the cancellation results,
the removal of all ten handlers and closure of the class loader. After
shutdown a second `LocalServer` reopens the same save. A fresh offline
profile checks the persisted blocks and lighting. The two visits decode
75 chunks and 25 forget packets. The Rust test independently checks the
region file, saved player position and stack counts before deleting the
temporary directory.

This live test covers one creative editing profile and a read-only
verification visit, plain item stacks and block edits within one chunk.
The manager and events run in Java. The host supplies a limited player
adapter backed by the packet profile, connected entity queue and Bukkit
permissions. Live callbacks cannot mutate blocks directly or load new
chunks. This creative probe does not use the launcher's survival loot or
experience callbacks. Entity coverage concerns this connected player only.

## Scheduler comparison scope

Mockito supplies the server, Java world boundary, player, chunk holder
effects, async scheduler and ancillary services. These disposable chunks
are independent of the local server. The probe constructs its own events
and reads only the type from a detached previous-state snapshot. It does
not drive Minecraft's player input, inventory, spawn protection, physics,
item/experience spawning, block entities, lighting or disk storage. Nested
native actions and direct writes to the staged target are unsupported.
The fixture is enabled on the western owner. The host orders two global
ticks before six western location ticks and four more global ticks after
disable. Native workers use condition variables to reproduce this order.
The test does not cover cancellation during a simultaneous global tick.
Bytecode processing passes through the original bytes. Each run uses the
scheduling plugin and two service fixtures in separate class loaders. It
excludes remapping, hot reload, live server startup, cross-world dispatch
and arbitrary plugin hosting. Plugin tasks and handles are scoped to the
synchronous test session.

## Thrown item events

The [launcher test](../../tests/plugin_launcher.rs) runs both a TCP plugin
session and a Java reference fixture. The following event checks use
synthetic Java entities in the reference fixture. They do not exercise
every callback over a live connection.

- [LaunchProbe](host/LaunchProbe.java) checks launch veto, consumption,
  velocity, egg hatching and ender pearl cooldown changes.
- [CombatProbe](host/CombatProbe.java) checks pearl damage cancellation and
  edits with a projectile damager. Its location uses the teleported player.
- [SplashProbe](host/SplashProbe.java) separates water and potion decisions
  and checks player intensity edits.
- [CloudProbe](host/CloudProbe.java) checks cancellation, cloud removal and
  the permission to create an empty cloud. Cloud application supports
  filtering and reordering original player targets.

The host can edit experience and suppress bottle impact effects separately.
Player target lists are bounded to 256 entries. Mob targets lack full
Bukkit handles. Custom cloud settings and arbitrary target additions are
outside the current adapter.

## Additional event checks

The [host fixture](../../tests/plugin_launcher.rs) probes projectile
collision and hit vetoes, status effect edits, water potion dousing,
Weaving, powder snow, slime splitting and five slime spawn reasons.
The [damage probe](host/CombatProbe.java) receives a detached block
state for a charged anchor. It checks cancellation and a changed damage
amount. The snapshot cannot resolve the live removed block. These probes
exercise the host callbacks separately from the TCP player scenarios.
