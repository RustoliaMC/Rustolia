# Overworld weather cycle

The global owner advances `WeatherClock` alongside the world clocks. A
paused game tick leaves the timers and raw levels unchanged. With only
`minecraft:advance_weather` disabled, the target flags and timers stay
fixed while rain and thunder levels still move by 0.01 per tick. The
unmodified fresh state first samples delays of 12,000 to 180,000 ticks
inclusive. Play uses an independently seeded random stream for the world.

Each connection remembers its last delivered levels. A full level sync
sets this baseline again on join and respawn. A delayed poll coalesces
intervening changes. Game event 2 marks the transition to visible rain and
1 marks clear weather. Changed raw intensities follow in order as 7 and 8.
Visible thunder uses the product of both levels, while event 8 uses the raw
thunder level even during dry weather.

The locked disposable world imports the copied overworld's weather document
when its outer `data/minecraft/weather.dat` is absent. Explicit saves and
shutdown update only that outer file. They retain unrelated NBT, recheck
the marker and validate any current document before an atomic replacement.
The clock, rules and weather snapshots come from the same tick. Each file
is committed independently. Only the three countdowns and two flags
persist. Restart reconstructs the initial levels as in
`ServerLevel.prepareWeather`. The source and copied dimension stay intact.

## Checks

Run the native tests with the following commands.

```sh
cargo test --locked --test weather --test level_weather
cargo test --locked --lib weather
```

After applying the pinned Java patches and exporting the registry, run the
differentials and the independent client cursor test.

```sh
cargo test --locked --test weather -- --ignored
cargo test --locked --test level_weather -- --ignored
cargo test --locked --lib weather_poll -- --ignored
cargo test --locked --lib respawn_state_matches_canvas_level_info_and_region_tick_packets -- --ignored
cargo test --locked --test play_parity -- --ignored weather_game_rule_tracks_storm_packets_and_resumes_countdowns_after_restart
```

`WeatherCycleTrace.java` runs the compiled Folia global tick gate,
`ServerLevel.advanceWeatherCycle`, `ServerLevel.tickSleep`, the real
`ServerPlayer` weather methods and the protocol 777 encoder without opening
a listener. Mocks supply the global owner, scheduler, rules, configured
sleep votes and network sink. Both implementations use a seeded
`LegacyRandomSource` for the comparison because Folia normally uses a
thread-local random source. The check compares every timer, flag, raw
float bit, visible predicate and encoded event across 15 scenarios,
363 actions and 532 packets. The cases include simultaneous transitions,
negative timers, clear overrides, dry thunder, a paused world, a frozen
weather rule and independent Canvas sleep reset settings.

The [loopback client](../play/LocalClient.java) joins a dry test world
with both the weather rule and daylight progression disabled. It enables
weather through the game-rule editor and checks the visible rain threshold
and each delivered pair of raw intensities. On reconnect it checks both
full storm snapshots. The saved rain and thunder timers each decrease by
the elapsed game time while the daylight clock stays at zero.

The [sleep comparison](../respawn/) checks live beds, the vote and both
weather reset options. Weather event cancellation, per-player plugin
weather, lightning and biome precipitation are outside this fixture.
