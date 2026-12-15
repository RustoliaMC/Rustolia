# Live scoreboard edits

A level-two player can create a sidebar and award a point with these commands.

```text
/scoreboard objectives add wins dummy
/scoreboard objectives setdisplay sidebar wins
/scoreboard players add @s wins 1
/scoreboard players get @s wins
```

The console can use a connected player's name. Use `/scoreboard players
reset @s wins` to remove one row or `/scoreboard objectives remove wins`
to remove the objective. Display slots include the player list, below-name
labels, the sidebar and team sidebars.

[The parser](../../src/commands/scoreboard.rs) accepts the objective
operations list, add, remove and setdisplay. The 43 criteria include `dummy`, `trigger`, `deathCount`,
`health`, `food`, `air`, `armor`, `xp`, `level` and the 34 kill counters below. Player operations include list,
get, set, add, remove, enable, operation and reset. The [command handler](../../src/play/game/command/scoreboard.rs)
checks write permissions on the objective and requires a live player for
writes. The pinned dispatcher rejects fake write targets in this path.
Multiple targets, arbitrary component labels and the
rest of the command tree remain open.

## Kill credit

Use `/scoreboard objectives add pvp playerKillCount` and
`/scoreboard objectives setdisplay sidebar pvp`. A kill updates
`totalKillCount` and `playerKillCount` for the killer. A supported mob
kill updates the total. A player from the blue team killing a player
from the red team can also earn a `teamkill.red` point. The victim
receives a `killedByTeam.blue` point. Each family has 16 color names.

[The live scenario](../combat/) checks the shared sidebar and the
individual scores. The [last attacker](../../src/play/game/life/credit.rs)
can retain credit for a subsequent fatal fall. The final damage type
remains the fall. The player must still be online and on the same owner.

## Score operations

`/scoreboard players operation @s wins += Alex wins` adds Alex's score
to the caller's. Both players must be online and owned by the same region.
The [console](../console/) uses a name on each side. Each score can
belong to a different objective.

| Operator | Effect on the target |
| --- | --- |
| `=` | Copy the source value. |
| `+=`, `-=`, `*=` | Add, subtract or multiply using signed 32-bit wrapping. |
| `/=`, `%=` | Divide with the quotient rounded down, or take the corresponding remainder. A zero divisor fails. |
| `<`, `>` | Keep the smaller or larger value. |
| `><` | Exchange the two values in one update. Each row keeps its own trigger lock and other data. |

The target must be writable. The source may be read-only except for
`><`, where Rust requires both objectives to be writable. Missing scores
start at zero. A failed operation can create a missing target row before
rejecting a source or a zero divisor. Existing values remain intact.

[CommandTrace.java](../commands/CommandTrace.java) exercises the pinned
[OperationArgument](../../canvas-server/src/minecraft/java/net/minecraft/commands/arguments/OperationArgument.java)
on all nine operators and eight values per operand, from the minimum to
the maximum signed integer. The [Rust comparison](../../tests/commands_parity.rs)
checks **576 results**, including both sides of swaps and division errors.
The [command corpus](../commands/) also includes 13 operation parses
and eight suggestion packets for names, objectives and operators. The
[two-player client](../play/LocalClient.java) checks a rejected division,
then `%=`, `-=`, `/=` and `><` on a visible team sidebar and checks the
saved scores on reconnect.

## One-use trigger scores

Create an objective with `/scoreboard objectives add vote trigger` and
enable a connected player with `/scoreboard players enable Alex vote`.
Alex can now run `/trigger vote`, `/trigger vote add -2` or
`/trigger vote set 3` once. The first form adds one. Re-enable the
objective for another use. A newly enabled row displays zero, and
changing the lock alone sends no score update. A zero increment still
consumes the authorization. Tab completion for `/trigger` shows the caller's
unlocked objectives. The `enable` argument suggests triggers missing or
locked for the target. The Java comparison checks 13 trigger
states and the two-player test checks saved authorization after restart.

## Comparison

[Global edits](../../src/play/time/scoreboard/edit.rs) recheck the board
snapshot before publishing. Player writes also check the entity on its
current region owner. Tests cover stale snapshots, pending score updates,
objective name collisions, resizing and reload order.

[DisplayEdits](DisplayEdits.java) produces 53 packets over 38 phases.
[The Rust comparison](../../src/play/game/scoreboard/edit_comparison.rs)
checks immediate, delayed and new viewers across slot switches, score
updates and resets. The [initial display fixture](../play/#visible-scoreboard)
separately compares 34 packets. The live test changes a blue team sidebar
and checks two players across a restart.

```sh
cargo test --locked --lib -- --include-ignored scoreboard_
cargo test --locked --test commands_parity -- --ignored
cargo test --locked --test play_parity -- --ignored canvas_visible_scoreboard canvas_trigger_
```
