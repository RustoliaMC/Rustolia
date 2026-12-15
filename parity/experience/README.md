# Player experience and orb trace

Run after applying Canvas patches and exporting the vanilla registry.

```sh
cargo test --locked --test experience --test experience_parity -- --include-ignored
cargo test --locked --lib -- --ignored owner_awards_collection_history_and_restart
```

The JDK 25 fixture executes the pinned `Player.giveExperiencePoints` and
`ExperienceOrb` methods. It checks float level transitions, Java packet
codecs, award denominations, group predicates, pickup with empty equipment,
Paper NBT and 300 ticks of movement. The floor and wall use Moonrise collision
resolution. The three trajectories exercise ground bounce, attraction to an
existing target and continuous immersion. Mockito supplies level lookups, the
Bukkit event dispatcher and network collaborators. The Rust owner test checks
per-recipe awards, disconnect cleanup, collection history and a mixed item and
orb restart in a temporary world.

This fixture covers ordinary XP gains. Mending, plugin event callbacks, sounds,
damage to orbs, world currents and Java's exact random stream at live spawn
are outside the comparison. The live lab stores these entities separately
in `rustolia.items.dat`. It does not modify copied Java entity regions.

## Commands and level changes

[ExperienceCommandTrace](ExperienceCommandTrace.java) drives the pinned
command callbacks through 393 cases. [The Rust replay](../../src/experience/command.rs)
compares accepted edits and queries, the first level eligible for a
sound, raw progress bits, total XP, score, rejected point sets and client
synchronization. Four extreme Java results produce a fraction of 1.0 or
NaN. Rust rejects those edits and preserves the previous savable state.

[The live command test](../../tests/play_parity.rs) checks both aliases,
a guest denial, self and named targets, feedback, recipient-only XP packets
and the two saved profiles. The [plugin fixture](../plugins/host/DeathClient.java)
checks a level change from 0 to 3 with 27 total XP after respawn.

[Orb fire checks](../../src/experience/fire.rs) exercise fire resistance,
damage, extinguishing and saved state. [Viewer checks](../../src/play/game/items.rs)
cover ignition and extinguishing metadata and the extra velocity update
on damage. These two checks are Rust regressions. Java comparisons of
those features and plugin damage events remain open.

```sh
cargo test --locked --lib -- --include-ignored experience_command orb_fire orb_flames
cargo test --locked --test play_parity -- --ignored canvas_xp_commands
```
