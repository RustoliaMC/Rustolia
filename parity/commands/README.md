# Player commands and throttling

[CommandTrace.java](CommandTrace.java) filters Canvas command trees to
the supported branches. The [comparison](../../tests/commands_parity.rs)
checks **19 encoded trees, 619 parse results and 402 suggestion packets**
against the pinned dispatcher and packet codecs. A separate comparison
checks [576 scoreboard calculations](../scoreboard/#score-operations).
The tree includes weather without separate argument examples.

## Help and permissions

The [full tree](../../src/commands/tree.rs) has 30 roots. The
[usage test](../../tests/commands.rs) checks 29 help lines. The three
region bar roots share one line, while time query and time set have separate
lines. The [live dispatcher](../../src/play/game/command.rs) filters the
tree, help, parsing and completions for the current player. Built-in names
remain reserved when hidden, including `canvas`. A plugin can still use
its own namespaced label.

Guests have `/help`, `/list`, the local `/spawn` shortcut and `/trigger`.
An operator must enable a trigger score before the player can use it.
Level 2 adds game-master commands. Region bars have a separate permission
described below. The server omits `/enchant` without the anvil tables,
`/seed` without a known seed and `/summon` in copied worlds. [The Java
operator client](../console/OperatorClient.java) checks filtered help,
permission changes and denials. [The plugin client](../plugins/host/LauncherClient.java)
checks native names alongside namespaced aliases.

## Boss bars and region bars

Level 2 grants [custom boss bars](../bossbar/). For example,
`/bossbar add raid "Incoming raid"` creates `minecraft:raid`. Completing
`/bossbar set ra` can now suggest that ID. The Java trace supplies three
saved IDs and three player names for **54 parses and 29 suggestions**.
The live handler reads current IDs for `get`, `set` and `remove` and
connected players for `set … players`.

[Canvas region bars](../region_bars/) use `/regionbar`, `/canvas:regionbar`
or `/canvas regionbar`. On a configured server these require level 3
or a grant of `canvas.command.regionbar`. The local unconfigured lab
allows them. The [Canvas registration](../../canvas-server/src/main/java/io/canvasmc/canvas/subcommands/RegionBarSubCommand.java)
and [Rust parser](../../src/commands/regionbar.rs) accept a bar type,
an optional target and an optional placement after the target.

- `/regionbar tps_bar` toggles the caller's TPS display.
- `/regionbar ram_bar @a` toggles each connected player's RAM display.
- `/regionbar tps_bar @s action_bar` changes placement without toggling
  the display. Use `boss_bar` to move it back.

Types and placements are case insensitive. The [suggestion handler](../../src/commands/suggest.rs)
offers both words for each of those arguments, even for a partial prefix,
and suppresses an exact match. Targets are `@s`, `@a` or one online name.
The trace checks **26 parses and 22 suggestions** across the three roots.
The [live test](../../tests/play_parity.rs) checks toggles, placement,
custom formatting and saved preferences after restart. The other Canvas
subcommands are outside this tree. The [host console](../console/#command-storage)
also supports storage data commands, which are absent from the player tree.

## Spawn, scoreboard and player edits

See [beds and respawn](../respawn/) for `spawnpoint` and `setworldspawn`
and [scoreboards](../scoreboard/) for objective, display and score edits.

The [login queue](../../src/play/game/command/mailbox.rs) sends named
commands to the target's current connection. Each login can queue 16
requests with a five-second expiry. The response commits the staged
edit. A cancelled request discards it. Neither connection needs to
wait for the other one. The console can target an online name.

- `/enchant @s efficiency 3` uses the main hand and the anvil snapshot.
  [The comparison](../../src/enchantments/command/comparison.rs) checks
  32 cases, including level limits and the Canvas item and compatibility
  switches. Uncapping permits levels through 255. Zero or a lower level
  does not remove an existing enchantment.
- `/experience` and `/xp` share [add, set and query](../experience/)
  for levels and points. These commands bypass orb pickup and Mending.
- `/clear @s #minecraft:logs 0` counts matching items. Omit zero to
  remove all matches or give a positive limit. A bare player command
  clears the player's own inventory. [The handler](../../src/play/game/command/clear.rs)
  includes armor, offhand, personal crafting inputs and the cursor. It
  leaves a workbench's grid alone. A live chest test checks the separate
  crafting preview and hidden equipment counter during clear and give.
  General component predicates and exact update timing remain open.

## Stopwatches

`/stopwatch create <id>` starts a global timer. An unqualified ID uses
the `minecraft` namespace. Only `query`, `restart` and `remove` suggest
existing IDs. The [live handler](../../src/play/game/command.rs)
reads the current list for each request and suppresses empty responses.
The command trace supplies five fixed IDs to Java's resource matcher.
The [socket test](../../tests/play_parity.rs) checks suggestions
after creation, restart of the server and removal.

`/stopwatch query <id> [scale]` displays elapsed seconds. The
[Java command](../../canvas-server/src/minecraft/java/net/minecraft/server/commands/StopwatchCommand.java)
multiplies those seconds by the scale (default 1) and converts the result
to an integer. This is the supplier's result. Canvas's
[global wrapper](../../canvas-server/src/minecraft/java/io/canvasmc/canvas/threadedregions/command/AbstractCommandExecution.java#L141)
returns 1 to Brigadier even when the callback reports a duplicate or
missing ID. [Rust](../../src/play/time/stopwatch.rs) also discards the
numeric result when sending feedback.

[StopwatchTrace.java](StopwatchTrace.java) runs the registered Java
command with a controlled monotonic clock and simulated global ownership.
The [replay](../../src/play/time/stopwatch/comparison.rs) checks 21 command
operations, three saves, three loads and eight elapsed-time edge cases.
It checks the Java wrapper return against 1 and compares the supplier
result, elapsed milliseconds, exact double bits and decoded saved data
against Rust. The
[store](../../src/stopwatches.rs) continues counting during frozen ticks
and resumes from `data/minecraft/stopwatches.dat` without counting time
offline. [Periodic saves](../config/README.md#logging-commands-locator-bar-and-autosave)
can be disabled independently.

## Difficulty

`/difficulty` queries the current level. The
[Java command](../../canvas-server/src/minecraft/java/net/minecraft/server/commands/DifficultyCommand.java)
accepts four literals in order, `peaceful`, `easy`, `normal` and `hard`.
Numeric IDs and mixed case fail. The [global handler](../../src/play/time/difficulty.rs)
rejects the current value and sends changes to connected players.
The [level override](../../src/difficulty.rs) preserves the lock flag.
The command can change a locked level, while Hardcore forces Hard on
change. A full save or shutdown persists the override. The
[two-player fixture](../play/LocalClient.java) checks permissions,
peer updates, unchanged-value errors and the next login after restart.

## Teams

The [Canvas registration](../../canvas-server/src/minecraft/java/net/minecraft/server/commands/TeamCommand.java#L71)
provides `list`, `add`, `remove`, `join`, `leave` and `modify`. It leaves
`emptyTeam` unregistered, so the trace checks that `/team empty Blue` fails.
The [parser](../../src/commands/team.rs) accepts a single player name or
`@s`. Omitting the member in `/team join Blue` selects the sender. Other
selectors, wildcard holders and UUID lookup are outside this subset.
Display names, prefixes and suffixes accept literal text components.
The other options cover color and reset, friendly fire, seeing invisible
teammates, name tag visibility, death message visibility and collisions.

The team branch adds 46 parse cases and 21 suggestion packets. Java's
compilation source has no live scoreboard, so the trace supplies five
team names to its normal suggestion matcher. The
[live dispatcher](../../src/play/game/command.rs) reads current team
and player names. A [two-player test](../../tests/play_parity.rs)
checks permissions, creation, duplicate rejection, color changes,
membership transfers, death message visibility, restart, leaving and
removal. The [scoreboard comparison](../../src/play/game/scoreboard/team_comparison.rs)
checks saved state and team packets separately. Command parsing and
packet checks alone do not establish combat or collision behavior.

## Status effects

The [level-2 handler](../../src/play/game/command/effect.rs) accepts
`/effect give <target> <effect> [seconds|infinite] [amplifier] [hideParticles]`
and `/effect clear [target] [effect]`. A target can be an online player
name, `@a` or the issuing player via `@s`. Bare clear acts on the player.
The console has no self target. Entity selectors, mob targets and other
selector arguments remain open.

The default is 600 ticks for a timed effect and one tick for an instant
effect. For instant effects the numeric duration already counts ticks.
Remote changes go through the receiving login's bounded command queue.
A combined reply counts successful targets. A weaker effect can outlast a
stronger one and enter its hidden chain without a visible update.

The [dispatcher comparison](../../tests/commands_parity.rs) adds 45 parses
and 30 completions. The [two-player check](../../tests/play_parity.rs)
covers permissions, mixed results, hidden Speed, reconnect, Trial Omen,
Hero of the Village, sounds, observer metadata and clearing both effects.

## Other level-2 commands

The [level-2 player dispatcher](../../src/play/game/command.rs) accepts
`/summon <entity> [<x> <y> <z>]` for cows, pigs, sheep, chickens, cats,
witches, zombies, spiders, skeletons, endermites, silverfish and slimes. The trace keeps the entity and position arguments
from [SummonCommand](../../canvas-server/src/minecraft/java/net/minecraft/server/commands/SummonCommand.java),
omits its NBT branch and limits suggestions to these twelve species.
The server supplies identifiers without tooltips. The Java trace looks
up the registered entity types, checks default feature flags and
summonability, and compares completions for short and namespaced prefixes.
It checks their resolved identifiers and positions, including the
default player position, centered integer X and Z, decimal coordinates
and relative offsets. It also compares incomplete commands and extra NBT.
An additional Rust check rejects a registered oak boat.

The [world owner](../../src/play/world/mobs.rs) requires an editable,
loaded chunk in the player's view and rejects witches, zombies, spiders,
skeletons, endermites, silverfish and slimes on Peaceful. Copied worlds omit `summon`. Other entity types, local
`^` coordinates and custom NBT remain unsupported. The command trace
does not verify spawning or gameplay effects.

Level-2 operators can use `/weather clear|rain|thunder [duration]` and
`/give <player|@s> <item> [count]`. The [give handler](../../src/play/game/command/give.rs)
accepts default components and up to 100 stacks. It checks that carried
items can still settle. Survival overflow is reserved for the recipient.
A [live client](../play/LocalClient.java) gives stone and a diamond to
another player, checks their display components and then checks the
saved inventories. Each fully accepted stack plays pickup audio and can
produce a one-tick visual item. These visual items are excluded from
pickups, hopper transfers and saves. A frozen chunk can retain up to 512
of them. General selectors and component patches remain open.

## Throttling

The [play listener](../../src/play/game.rs) counts unsigned commands after
dispatch, including plugin cancellations. Commands and chat have
[separate counters](../../src/play/game/chat.rs). The properties
`command-spam-threshold-seconds` and `chat-spam-threshold-seconds` both
default to 10. Each action adds 20 and each player tick subtracts one
from a positive counter. Reaching 20 times the configured value triggers
`disconnect.spam`. A nonpositive threshold disables that counter.

As in the [Canvas listener](../../canvas-server/src/minecraft/java/net/minecraft/server/network/ServerGamePacketListenerImpl.java#L2867),
operators still accumulate counts but are exempt from both kicks. The
unconfigured lab exempts commands and retains its chat limit. Signed
commands and custom Spigot spam exclusions remain unsupported. The
native counter test covers the threshold and decay. The Java command
trace does not exercise live spam disconnects.
