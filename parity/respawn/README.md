# Beds, sleep and respawn

For a quick check in an editable Overworld, use `/give @s red_bed`, place
it on two clear blocks and use it in daylight. The first use sets a
personal spawn even if the bed rejects sleep. Set `/time set night` and
use the bed again. With the default rules, the vote passes once all
eligible players have slept for 100 ticks.

## What is compared

- [RespawnTrace](RespawnTrace.java) and [the Rust replay](../../src/play/game/life/bed_comparison.rs)
  check 70 saved spawn configurations. For 66 of them the comparison
  includes a landing search, with 58 valid positions and eight failures.
  The search checks facing, collision, hazards, bunk beds and forced
  positions. Waking and respawning have different fallback behavior.
- [SleepTrace](SleepTrace.java) and [the clock replay](../../src/play/time/sleep/comparison.rs)
  compare 19 sleep votes and 57 brightness and weather cases. The
  global clock excludes spectators, distinguishes lying down from deep
  sleep and applies the two Canvas weather reset options independently.
- [The two-player client](../play/LocalClient.java) checks a partial vote,
  manual withdrawal, re-entry, occupied block halves, sleep metadata,
  automatic waking and movement and placement after the skip. A second
  scenario reopens a saved bed spawn and then removes the bed. The next
  death reports the missing block before the fallback view loads.
- [The live plugin fixture](../plugins/host/RespawnClient.java) checks the
  bed head and event order, cancels entry and manual exit, then accepts
  each retry. A deep sleep veto at tick 100 leaves the player in bed
  without counting them toward the skip. On another sleep, the clock
  event cancels the first skip and changes the retry to 2,345 ticks.
  The respawn callbacks distinguish a bed from ordinary spawn.

## Spawn commands and storage

`/spawnpoint` sets a forced point. A level-two player can use their own
position or specify a player and coordinates with optional yaw and pitch.
The forced destination is checked at death. The profile stores both
angles. The pinned asynchronous death path uses zero pitch on arrival.

`/setworldspawn` changes the compass destination, protection center
and default for new players. [World spawn storage](../../src/play/world/save/world_spawn.rs)
keeps an override in `rustolia.spawn.dat` beside the disposable world's
files. It leaves the original terrain spawn and copied level metadata
intact. A missing destination in a copied save is rejected.

All 16 ordinary bed colors use paired edits in writable native worlds,
including across a chunk seam. Copied saves lack live bed occupancy edits.
Respawn anchors, straw beds, travel between dimensions and full Adventure
markup remain open. The check uses real packet codecs. Rendering and
loading behavior in a graphical client still need verification.

After generating the registry and play snapshots, run from the repository root.

```sh
cargo test --locked --lib -- --include-ignored bed_ personal_respawn sleep_ world_spawn_
cargo test --locked --test play_parity -- --ignored canvas_bed_ canvas_sleep_ canvas_spawnpoint_ canvas_setworldspawn_
cargo test --locked --test plugin_launcher -- --ignored canvas_respawn_detaches
```
