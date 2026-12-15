# Loading a world and returning after death

The reference is the patched 26.3 play protocol, version 777. From the
repository root, use JDK 25 and run the following checks.

```sh
./gradlew applyAllPatches
cargo test --locked --test registry_parity -- --ignored
cargo test --locked --lib play::game::client_load -- --include-ignored
cargo test --locked --lib play::game::level_info -- --ignored
cargo test --locked --lib play::game::respawn_tests -- --ignored
cargo test --locked --lib dead_login_chunk -- --ignored
cargo test --locked --test respawn_experience -- --ignored
```

These tests run in memory and use temporary directories. No Java probe
starts a game server. The separate [loopback checks](../play/) and
[plugin fixtures](../plugins/) use temporary ports and fresh saves.

## Client readiness

[ClientLoadTrace.java](ClientLoadTrace.java) encodes the empty serverbound
player-loaded packet with the real play codec. It runs the patched listener's
load, completion, timeout and death methods and records the Bukkit callback.
A mocked plugin manager records the player and timeout bit. The Rust test
compares all 209 steps including completion before tick 60, expiry at tick 60,
late and duplicate confirmations, unload and restart.

Teleport acceptance and world readiness are separate. A player may
acknowledge a teleport before receiving the terrain. Movement, block
interaction, item use and ordinary damage stay gated during loading.
A peer that sends both confirmations can play immediately. A client
that omits the loaded packet falls back to the player tick timer.
The optional plugin host reports the transition once per completed load.

## Fatal fall and cancellation

[DeathTrace.java](DeathTrace.java) calls the patched `ServerPlayer.doTick`,
`hurtServer` and `die` methods and both real `ServerLevel` broadcast
methods. The player is outside the world's tick list. Mocks supply the
health changes, two Bukkit decisions, a literal death-screen message and
a network recipient. The probe sets the experience cache to the same
sentinels used at login and after placement. The [Rust test](../../src/play/game/respawn_tests.rs)
compares the IDs, order and payloads of nine encoded packets.

| Step | What the player receives |
| --- | --- |
| Two initial ticks | Health, then zero XP once |
| Vetoed fall | Damage, then restored health of nine |
| Fatal fall | Damage, combat kill screen, death animation, then zero health |
| Two ticks after placement | The first tick repeats the placement XP. The following tick sends no duplicate. |

The Rust test also tracks a nearby player and a player 96 chunks away.
Only the nearby player receives the victim's damage and death animation.
Neither observer receives the victim's private health or death screen.
The [plugin comparison](../plugins/) separately exercises the death event
factory, item edits, revival and both respawn events.

## Destination state

[RespawnTrace.java](RespawnTrace.java) records three placement packets using
Canvas codecs and invokes the real `PlayerList.sendLevelInfo` for clear,
rainy and stormy conditions. It uses an initialized default border, a mock
clock at game time 53 with an empty clock map, a mocked level and a real
running region tick manager. The reference emits 26 packets. The Rust test
compares each packet ID, payload and order. The initialized border's warning
time is 300 ticks. The pre-initialization value of 15 would be wrong here.
Rain without thunder omits the zero thunder update. The separate live
client requires the full Overworld clock map.

On join, the patched player list sends level information on both sides
of player list initialization. On respawn, the placement path sends the
default spawn twice and restores difficulty, experience and level state
before reattaching the chunk loader. Rust forgets all 25 old chunks,
sends the load-start event and rebuilds the view even when the center
has not changed. The memory test verifies overlap, negative coordinates,
a distant region, repeated requests, early saves and withheld position
confirmation. The client checks the full batch before sending its ACK.

## Reconnecting on the death screen

The patched player list sends a standalone chunk at the saved death
location so the client can finish loading even if no ordinary terrain
has arrived. [DeadJoinTrace.java](DeadJoinTrace.java) encodes a real
`EmptyLevelChunk` at (-102, 98) with 24 sections of plains and air.
The fixture provides no available light layers. Rust compares the whole
packet after sorting the three heightmap entries by key. The fallback
does not enter the delivery cache. The [four-visit test](../play/) checks
that a complete real view follows, then a new view on respawn.

Death clears fire and freezing. Active effects survive the death-screen
save and are removed on respawn. [ResetTrace.java](ResetTrace.java) calls
`ServerPlayer.reset` with real experience and score operations on a
controlled player. The [comparison](../../tests/respawn_experience.rs)
checks progress bits, level, total, score, seed and pending Bukkit fields
in twelve cases. These include retention, signed point awards, underflow
and crossing the level thresholds at 15 and 30. The comparison assumes
nonnegative starting levels and totals. Rust clamps negative proposed
levels and totals even when Java could retain them.

The comparison covers the supported Overworld and the indicated packets.
It does not evaluate a graphical client's rendering, other dimensions, bed
or anchor selection, all attributes and metadata, custom per-player weather,
or frozen-region transitions. See [saved level settings](../level/) for
the border projection and [weather](../weather/) for subsequent ticks.
