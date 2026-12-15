# Saved level and dimension settings

The fixtures use temporary directories and the patched Java 25 classes.
They run without a game server or listener. Apply the patches and build the
Java classes before running these checks.

```
cargo test --locked --test level --test level_border --test level_weather -- --include-ignored
cargo test --locked --lib play::world::save::settings
cargo test --locked --lib difficulty_overrides_reload_in_canvas -- --ignored
```

`LevelTrace.java` uses Java and Rust session locks during a read-only save
inspection. It also checks that a fresh metadata export carries forward
unknown fields, with only the chosen game time, level name and spawn changed.

## Difficulty

[DifficultyTrace.java](DifficultyTrace.java) writes the pinned
`PaperLevelOverrides` records and reopens eight disposable saves after
[Rust changes the difficulty](../../src/difficulty/comparison.rs).
The cases cover all four levels, a locked setting, hardcore enforcement,
metadata fallback and a fresh native world. An incomplete
`difficulty_settings` record defaults as a unit to normal, unlocked and
non-hardcore. A valid per-dimension override takes precedence.

One source record uses raw NBT. The other overrides use gzip. Only
SavedData accepts either encoding. Player files and `level.dat` still
require gzip. A change writes `data/paper/level_overrides.dat` in the
disposable wrapper on a full save or shutdown. The test compares the
original metadata and dimension override bytes before and after the edit.

## World border

`Dimension::world_border(fallback_game_time)` reads the dimension-local
`data/minecraft/world_border.dat` in the current 26.3 SavedData format.
The initial game time comes from Paper's `level_overrides.dat` when present,
otherwise from `level.dat`. The reader accepts gzip and raw NBT, rejects
unsafe paths and incompatible records, and leaves the files unchanged.
Missing files use the initialized vanilla defaults in play. The initialized
warning is 300 ticks. The temporary field value of 15 in Java's constructor
is replaced when `ServerLevel.getWorldBorder` applies the initial settings.

`WorldBorder::at(game_time)` projects the current diameter and remaining
duration using the saved start diameter, target, and ticks left. It never
uses wall-clock time. A zero duration or equal target yields a stationary
border. `BorderState::initialize_body(absolute_max_size)` encodes the
protocol 777 packet body. The server supplies the absolute size limit
separately. Damage and safe-zone values are available to callers.

`BorderTrace.java` writes and reopens seven dimensions with Canvas
`SavedDataStorage`, including a partially advanced transition. It samples
the patched Java border and encodes 91 initialize packets covering default,
static, growing, shrinking, equal-size, long-duration and wrapping-time cases.
Rust compares the exact packet bytes, damage, safe zone and anchor times.
This projection assumes one border update per elapsed game tick. The Canvas
global border can still advance during a game-time freeze. Border mutations,
plugin overrides, independent frozen-time updates and collision or damage
enforcement are outside the loader.

## Initial weather

`Dimension::weather()` reads `data/minecraft/weather.dat` using the same
bounded, read-only path. Missing settings default to clear weather. The
loader retains the three signed countdowns and both saved flags.
`WeatherData::initial_levels()` follows `ServerLevel.prepareWeather` in
a weather-capable overworld. A saved thunder flag without active rain
yields zero initial rain and thunder. The saved flag is retained.

`WeatherTrace.java` writes and reopens five Canvas weather records through
`SavedDataStorage`. It invokes the real initialization method with a mocked
weather-capable level, checking all flag combinations, countdowns, initial
levels and the level's rain and thunder predicates. The loader does not
advance weather, process lightning, evaluate biome precipitation or alter
the save. Respawn packet checks are separate from this file comparison.

On Linux, the copied-save startup check opens a disposable overworld twice,
verifies the dimension clock anchor, locked difficulty and storm intensity,
and compares both the original and copied files. Corrupt border or weather
records must fail startup without being replaced.

The [weather cycle checks](../weather/README.md) cover subsequent ticks,
per-connection updates and persistence in the disposable wrapper.

## Built-in dimensions

[DimensionTrace](DimensionTrace.java) reads the normal world preset and
compares the three dimension identifiers, section ranges, logical heights,
skylight, scales and generator sea levels. The Nether has 256 blocks of
build height with a logical ceiling of 128. The flat test world sends a
sea level of −63 on both login and respawn. See [portal checks](../portal/)
for contact and exit calculations.
