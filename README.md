<div align="center">
  <img src="https://avatars.githubusercontent.com/u/369698431?v=4" alt="Rustolia Logo" width="160">

  <h1>Rustolia</h1>

  <p>
    A native Rust implementation of the region-threaded <a href="https://github.com/CraftCanvasMC/Canvas">CanvasMC</a> server for Minecraft Java 26.3 (protocol 777), with an optional JVM sidecar for running Folia and Paper plugins.
  </p>

  <p>
    <img src="https://img.shields.io/badge/Rust-000000?logo=rust&logoColor=white" alt="Rust">
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPLv3-blue.svg" alt="GPL-3.0 License"></a>
    <a href="https://bstats.org/plugin/server-implementation/Rustolia/36076"><img src="https://bstats.org/signatures/server-implementation/Rustolia.svg" alt="bStats"></a>
  </p>

  <p>
    <a href="https://rustolia.org/">Website</a>
    ·
    <a href="#quick-start">Quick Start</a>
    ·
    <a href="https://github.com/RustoliaMC/Rustolia/issues">Report an Issue</a>
  </p>
</div>

## Quick Start

**Requirements:** Stable Rust & Cargo. JDK 25 is only needed to build the initial Minecraft registry snapshots, run Java parity checks, or host plugins.

```sh
scripts/start-rustolia.sh
```

This prepares the local registry snapshots under `target/registry/`, builds Rustolia in release mode, and starts a server in `Rustolia-server/` (pass a directory as the first argument to use another location).

Run `./rustolia` from the server directory, or use `rustolia server [dir]` to select it explicitly. Rustolia creates `plugins/` and starts the JVM host when it finds plugin JARs there. Use `--plugins <jar-or-dir>...` to select the inputs, `--no-plugins` for native startup, or `preflight-plugins <path>...` to check JARs without starting a server.

For a standalone installation, place the registry, gameplay, and terrain snapshots under `data/` beside the binary. For plugins, also install JDK 25 and place `launch.sh`, the `rustolia_jvm` shared library, and the host runtime JARs under `plugin-host/`. The launcher also accepts dependency JARs under `plugin-host/lib/` and an optional `plugin-host/jvm.args`. Set `RUSTOLIA_DATA_DIR` or `RUSTOLIA_PLUGIN_HOST_DIR` to override these locations.

A compatible Java 26.3 world opens directly under its configured `level-name`. Rustolia holds its `session.lock` while the server runs and saves supported chunk and player edits in place.

## Paper world settings

Rustolia parses these settings in `paper-world-defaults.yml` and `paper-world.yml` for configuration compatibility. They are currently unenforced by the native server.

| Setting | Unenforced behavior |
| --- | --- |
| `entities.spawning.despawn-ranges` | Per-category soft and hard mob despawn distances |
| `entities.tracking-range-y` | Per-category vertical entity tracking range |
| `entities.spawning.creative-arrow-despawn-rate` and `entities.spawning.non-player-arrow-despawn-rate` | Arrow despawn timers for creative and non-player arrows |
| `chunks.auto-save-interval` | Per-world autosave cadence |
| `chunks.entity-per-chunk-save-limit` | Per-type limits when saving entities in a chunk |
| `chunks.delay-chunk-unloads-by` | Delay before unloading chunks |
| `feature-seeds.features` | Per-feature seeds during world generation |

## Verification

```sh
scripts/check-rustolia.sh          # Native formatting, Clippy, inventory, and tests
scripts/check-rustolia.sh --java   # Full parity suite including Canvas/JVM checks
```

## Command notes

Some Java-side commands inherited from Paper, Folia, or Canvas are documented
here so operators know what Rustolia actually runs.

### `/dialog`

`/dialog show <targets> <dialog>` and `/dialog clear <targets>` open and close
dialogs on the selected players. `<dialog>` is either a namespaced id from the
`minecraft:dialog` registry (`minecraft:server_links`,
`minecraft:custom_options`, `minecraft:quick_actions`, or any datapack-defined
id) or an inline dialog NBT compound written directly after the target
selector. The command reports the single name or count of players it actually
reached; a target that is not currently online is silently skipped.

### `/return` inside `.mcfunction`

`/return` ends **only** the function frame that runs it:

- `/return <value>` stores `<value>` as the frame result and unwinds the
  current function; the caller resumes on the line after its `function ...`
  call.
- `/return fail` stores `0` and clears the success flag for the current
  function; the caller again continues normally.
- `/return run <command>` runs `<command>` once, adopts its exact result and
  success as the frame's return value, then unwinds only the current frame.

The value a frame returns becomes that function's result and success flag, so
an enclosing function keeps running after the inner call and can capture the
returned value (for example with `/execute store result|success ...
run function ...` when the command runtime is available).

### `/jfr`

`/jfr` is the Paper and Canvas command that drives the JVM Flight Recorder.
Rustolia is a native Rust server with no JVM Flight Recorder to attach to, so
`/jfr` is not registered. Use `/profiler` for sampling profiles and `/tps` for
tick-rate and MSPT breakdowns instead.

### `/timings`

`/timings` is the deprecated Paper profiler that Paper, Folia, Canvas, and
Rustolia have all replaced with Spark. Rustolia registers `/profiler` (and its
`sampler` alias) for Spark-backed profiling and `/tps` for tick-rate
statistics; `/timings` itself is not registered.

## Documentation & License

- [PORTING.md](PORTING.md) — Active porting status and workflow
- [PORTING-REFERENCE.md](PORTING-REFERENCE.md) — Release gates and Canvas parity reference
- [LICENSE](LICENSE) — GNU General Public License v3.0 (derived from upstream CanvasMC / Folia / Paper)
