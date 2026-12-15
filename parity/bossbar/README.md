# Custom boss bars

Level 2 players and the [host console](../console/) can create a named bar,
set its progress and assign it to players. This example shows a quarter-full
bar to everyone currently connected.

```text
/bossbar add demo "Progress"
/bossbar set demo style notched_10
/bossbar set demo value 25
/bossbar set demo players @a
/bossbar get demo value
```

The default namespace is `minecraft`, so `demo` resolves to `minecraft:demo`.
New bars are visible, white and continuous, with a value of zero, a maximum
of 100 and no assigned players. Use `/bossbar list` to inspect the bars and
`/bossbar remove demo` to delete one. The [command parser](../../src/commands/bossbar.rs)
and [handler](../../src/play/game/command/bossbar.rs) support these fields.

| Field | Accepted by `set` | Available through `get` |
| --- | --- | --- |
| `name` | Literal text. Quote labels containing spaces. | No |
| `color` | `pink`, `blue`, `red`, `green`, `yellow`, `purple`, `white` | No |
| `style` | `progress`, `notched_6`, `notched_10`, `notched_12`, `notched_20` | No |
| `value` | Nonnegative signed 32-bit integer | Yes |
| `max` | Positive signed 32-bit integer | Yes |
| `visible` | `true` or `false` | Yes |
| `players` | One online name, `@s`, `@a` or no argument | Yes |

The stored value can exceed the maximum. The client sees progress capped
at 100%. Hiding a bar preserves its assignments. **Setting players replaces
the whole audience**, including offline assignments. An omitted name, an
unmatched name or `@s` from the console selects nobody. Use
`/bossbar set demo players` to clear the audience deliberately.
Assignments follow player UUIDs across disconnects and restarts.
`@a` selects the current roster once. The players query lists connected
members. Other selectors and rich text in command labels remain unsupported.

## Visibility and persistence

The [global store](../../src/play/time/boss.rs) records up to 256 changes.
Each connection receives changes for its visible bars. A new connection
or one that falls behind that history receives the current view.
[Region bars](../region_bars/) share the [packet format](../../src/protocol/boss.rs)
but have their own settings and [commands](../commands/#boss-bars-and-region-bars).

[Saved data](../../src/play/time/boss/saved.rs) lives in
`data/minecraft/custom_boss_events.dat`. A missing `Visible` field in a saved
record means hidden. Supported records keep the screen darkening, boss music
and world fog flags, which the command cannot edit. Unsupported records stay
in the save and reserve their IDs. They are excluded from commands, suggestions
and display. A copied world can supply the initial data. The outer save
receives subsequent writes. `autosave.autosave-custom-boss-events` controls
periodic saves. Manual saves and shutdown still include these changes.

## Verification

- [CommandTrace.java](../commands/CommandTrace.java) registers the pinned
  [BossBarCommands](../../canvas-server/src/minecraft/java/net/minecraft/server/commands/BossBarCommands.java).
  The [command comparison](../../tests/commands_parity.rs) includes the
  boss bar tree, 54 parses and 29 suggestions. `get`, `set` and `remove`
  complete known IDs. The fixture supplies three IDs and three player names.
- [BossPackets.java](BossPackets.java) uses the actual Java event classes
  and packet codec with a mocked player and network sink. The
  [byte comparison](../../src/protocol/boss/comparison.rs) covers 38 steps
  and 31 packets, including all seven colors, five styles, eight flag
  combinations, hidden changes, reconnects and a second bar.
- [BossSaved.java](BossSaved.java) saves three events, including a translated
  label that Rust preserves without displaying. The
  [saved-data comparison](../../src/play/time/boss/saved/comparison.rs)
  checks decoded NBT before and after seven edits, allowing for UUID set
  order, and verifies the source files remain unchanged.
- The [two-player client](../play/LocalClient.java) checks guest denial,
  live ID completion, assigning both players, style and value changes,
  hiding, showing, reconnecting after restart and removal.

With JDK 25, assembled Canvas sources and the [registry snapshot](../registry/),
run these checks from the checkout root.

```sh
cargo test --locked --lib -- --include-ignored boss
cargo test --locked --test commands_parity -- --ignored
cargo test --locked --test play_parity -- --ignored canvas_bossbar_
```
