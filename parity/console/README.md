# Rustolia host console

## Start a local server

From the checkout root, run the [launcher](../../scripts/start-rustolia.sh).
It uses JDK 25 to prepare missing or outdated vanilla snapshots.

```sh
./scripts/start-rustolia.sh Rustolia-server
```

After the first build, use `target/release/rustolia server [root]`.
The root defaults to `Rustolia-server` and contains `server.properties`
and the `level-name` subdirectory (default `world`). For Java saves,
[stage a copy](../../README.md#inspect-and-copy-an-existing-save) first.

Rustolia preserves existing properties. A generated file sets `online-mode=true`
and `white-list=false`. Omitting `white-list` in a custom file enables it.
For a flat world, set `level-type=flat` before first launch.

Connect to the loopback address printed after `Ready on`, normally
`127.0.0.1:25565`. Use `server-port=0` for a free port. Exit with `stop`
or Ctrl+C. Closing stdin leaves `server` running.

The four-player `play` and `terrain` labs exit on stdin EOF. They default to
offline login and unrestricted lab commands. A configuration directory
enables `online-mode` settings and `ops.json`. Only `server` loads admission
lists. The status-only `serve` and [JVM plugin host](../plugins/) consoles
are separate.

## Host commands

Enter one command per line, optionally prefixed by `/`. Brackets mark
optional arguments. Use `help` for a summary.

| Command | Effect |
| --- | --- |
| `list [uuids]` | Show connected players and the advertised limit. |
| `say <message>` | Broadcast as `[Server]` unless chat is hidden. |
| `kick <player> [reason]` | Queue a disconnect and player save. |
| `status`, `tick query [target]` | Show tick rates, workers, regions, chunks and pending tasks. |
| `tick rate <tps>` | Set a target of 0.01 to 10,000 TPS. |
| `tick pause <target>`, `tick play <target>` | Pause or resume at a tick boundary. `resume` aliases `play`. |
| `tick sprint <ticks> <target>`, `tick walk <target>` | Sprint for up to 100,000 ticks or end a sprint. |
| `seed` | Show the seed if available. |
| `summon <entity> [x y z]` | Spawn a supported [adult mob](../play/#living-mobs). Relative coordinates use world spawn. The console temporarily loads the target view even without a player. |
| `spawnpoint <players> [x y z [yaw pitch]]`, `setworldspawn [x y z [yaw pitch]]` | Set a [personal or world spawn](../respawn/). Use an online name or `@a` for personal spawns. |
| `give <player> <item> [count]`, `clear <player> [item] [maxCount]` | [Give or clear items](../commands/). Set the clear limit to zero to count matching items. |
| `effect give <player\|@a> <effect> [seconds\|infinite] [amplifier] [hideParticles]`, `effect clear <player\|@a> [effect]` | Apply or clear [effects](../commands/#status-effects) for online players. |
| `enchant <player> <enchantment> [level]` | Enchant a connected player's main-hand item. |
| `experience <action> <player> …`, `xp <action> <player> …` | [Add, set or query](../experience/) experience points or levels. |
| `time query <field>` | Query `time`, `gametime`, `day` or `day repetition`. |
| `time set <value>` | Set a time or choose `day`, `noon`, `night` or `midnight`. |
| `difficulty [level]` | Query the current level or select `peaceful`, `easy`, `normal` or `hard`. Online players receive the update. |
| `team list [team]` | List teams or the members of one team. |
| `team add <team> [displayName]`, `team remove <team>` | Create or remove a team. Quote a label containing spaces. |
| `team join <team> <name>`, `team leave <name>` | Move a single online player or offline score holder. The host must supply a name. |
| `team modify <team> <option> <value>` | Set a literal display name, prefix or suffix, team color, friendly fire, friendly invisibility, name tag or death message visibility, or collision rule. |
| `scoreboard objectives …`, `scoreboard players …` | Manage [objectives, displays and scores](../scoreboard/), including arithmetic, swaps and one-use triggers. |
| `bossbar <action> …` | Add, remove, list, set or query a [custom boss bar](../bossbar/). |
| `regionbar <type> <players> [placement]` | Toggle a [TPS or RAM display](../region_bars/) for a name or `@a`. Giving a placement changes where it appears without toggling it. |
| `data get storage …`, `data merge storage …`, `data remove storage …` | Inspect or edit [named NBT compounds](#command-storage). |
| `stopwatch <action> <id> [scale]` | Use `create`, `query`, `restart` or `remove`. Only a query accepts a scale. The console displays unscaled seconds. |
| `weather <type> [duration]` | Choose `clear`, `rain` or `thunder`. Omitted durations are random. |
| `gamerule <rule> [value]` | Read or set a rule, e.g. `gamerule keep_inventory true`. |
| `save-all [flush]`, `stop` | Save while running or save and shut down. |

Tick targets are `global` for the global scheduler and `server` for global
plus all current regions. To target one loaded region from the console,
use absolute block coordinates such as `tick query 40 42` or explicit
chunk coordinates such as `tick query chunk 2 2`. No chunks load on
demand. This extends Canvas’s player-only coordinate syntax to the host.
Time and weather accept ticks by default or
suffixes `t`, `s` and `d`. For example, `weather clear 60s` sets 1200 ticks.
Some [game rules](../gamerules/) have no gameplay effect yet.

The [host dispatcher](../../src/play/time/console.rs) shares the player
grammar for world commands. Use a connected name when a command needs a
player. The console has no player for `@s`. In particular, `bossbar set
demo players @s` clears the audience. The host can enable a trigger with
`scoreboard players enable Alex vote`. Running `trigger` itself requires a
player, even though the host help lists it.

## Command storage

These [storage commands](../../src/console/data.rs) are available only
on the host console. For example, these lines write two rows, query a
scaled value and remove one field from each row.

```text
data merge storage fixture:chest {rows:[{n:3},{n:-5}],nums:[I;1,2,3]}
data get storage fixture:chest rows[-1].n 0.5
data remove storage fixture:chest rows[].n
data get storage fixture:chest
```

The scaled query returns `-3` because the result rounds down. A query
without a path returns the entire compound. A path must select one value
for `get`, and a scale requires a numeric value. [Paths](../../src/console/data/path.rs)
accept quoted keys, signed list or array indices and `[]` selections.
Merges combine nested compounds and replace other values. An unchanged
merge or removal reports failure. The console rejects paths over 64 nodes,
match predicates and commands over 32,767 UTF-16 units. Entity and block
targets and `data modify` remain unsupported.

[Storage](../../src/play/command_storage.rs) writes one file per namespace.
The example stores the key `chest` under `data.contents` in
`data/fixture/command_storage.dat`. Unqualified IDs use `minecraft`.
Reading a missing key returns an empty compound without creating a file.
Copied worlds can supply the initial records. Changes go to the outer save.

## Operator access

On `server` and configured labs, `op <name>` and `deop <name>` update
`ops.json`. Grants use `op-permission-level`. Online mode requires a connected
verified player for grants. Offline mode derives UUIDs from exact names.
**Offline names provide no authentication.**

Guests and operators below level 2 get `help`, `list`, `spawn` and `trigger`.
Level 2 adds game-master commands, including `/difficulty`, `/team`,
`/scoreboard` and `/bossbar`. Level 3 or a `canvas.command.regionbar`
grant adds [all three region bar roots](../commands/#boss-bars-and-region-bars)
with a single help line. Players can use `@s` for themselves or omit the
name when joining a team. Canvas omits `team empty` from its command tree.
Moderation and checkpoints stay with the host.

All operators bypass the whitelist. Only `server` honors
`"bypassesPlayerLimit": true` in `ops.json`. These operators use ordinary
slots first, then can join above `max-players`. Extra slots equal the
distinct bypass UUIDs at startup. New grants have no limit bypass.

## Dedicated admission

- `whitelist list`, `whitelist add <name> [uuid]` and
  `whitelist remove <name> [uuid]` manage `whitelist.json`.
- `ban <name> [uuid] [reason]` adds a permanent ban to `banned-players.json`
  and disconnects the matching UUID. `banlist [players]` lists active bans.
  Use `pardon <name> [uuid]` or `pardon <uuid>` to remove one.
- `whitelist reload` reads **both** lists. A failed reload keeps both previous
  lists. External edits block writes to the changed file until reload.
  Restart after editing `ops.json` or `server.properties`.

Use `list uuids` for connected players. In online mode, adding a disconnected
player to either list requires a hyphenated UUID. The console skips remote
lookups. A unique stored name suffices for removal. Active bans override
operators and whitelist entries. Dated bans expire automatically. IP bans
and live `whitelist on` or `whitelist off` commands are unsupported.

Set `white-list=true` to restrict logins. Also set `enforce-whitelist=true`
to disconnect unlisted non-operators after a successful reload, whitelist
removal or deop. Otherwise whitelist edits apply to future logins.

## Saves

`save-all` pauses connections at packet boundaries while ticks continue.
The saved inventory accounts for cursor and temporary menu items without
closing the live menu. The ten-second player wait excludes later world
writes. A failed save can leave some files updated. On Unix, `flush` also
syncs the world directory and its `data` and `players` subdirectories.

The dedicated host reads `autosave.autosave-frequency` from
`config/canvas-server.yml`. Set `0s` to disable its periodic checkpoints.
The [periodic checkpoint](../../src/play/autosave.rs) uses the
`autosave-time`, `autosave-weather`, `autosave-stopwatches`,
`autosave-gamerules`, `autosave-scoreboards`, `autosave-custom-boss-events`,
`autosave-command-storage`, `autosave-maps` and `autosave-players` switches
in that section to select the saved data.
Turning off player autosaves also defers coupled chunk, mob and ground
checkpoints when players are active. There is a separate 30-second
player checkpoint when player autosaves are enabled.
A mob checkpoint preserves the resident UUIDs and records which generated
chunks have already spawned creatures. Ground entities and living mobs share
one snapshot boundary. Their files are still replaced separately.

Manual saves and shutdown include stopwatch values, scoreboards, custom
boss bars, command storage and any change to difficulty. The level override
is outside the periodic selection.
The [chunk checkpoint](../../src/play/world/dirty.rs) waits for active
simulation callbacks to publish their edits before saving the affected chunks.
A save can still stop between writes to different files.

Asynchronous region saves,
progress logging and low-space warnings remain outside this implementation.

## Verification

With JDK 25, assembled Canvas sources and the [registry snapshot](../registry/),
run these checks from the checkout root.

```sh
cargo test --locked --lib play::checkpoint
cargo test --locked --lib play::command_storage
cargo test --locked --test console_parity -- --ignored
```

The [console fixtures](../../tests/console_parity.rs) drive the Rust lab
with Java protocol clients and compare list, team and save output, player and
chunk persistence, failed writes and retries, operator levels and live
permission changes against pinned Canvas readers and command registrations.
The [console client](ConsoleClient.java) checks team membership before login,
ten command storage requests and their saved NBT, and a named player's
region bar placement. The [operator client](OperatorClient.java) checks
command trees, filtered help, suggestions and access before and after
granting and revoking a role.
They do not start a Java server or cover every dedicated command.

For a manual check, start a disposable server, run `list uuids`, `status`,
`time set noon`, `save-all flush` and `stop`. Restart with the same root and
check `time query time`, `whitelist list` and `banlist players`.
