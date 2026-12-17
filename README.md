# Rustolia

Rustolia is a native Rust implementation of the region-threaded [CanvasMC](https://github.com/CraftCanvasMC/Canvas) server for Minecraft Java 26.3 (protocol 777), with an optional JVM sidecar for running Folia and Paper plugins.

[![License: GPL-3.0](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)
[![bStats](https://bstats.org/signatures/server-implementation/Rustolia.svg)](https://bstats.org/plugin/server-implementation/Rustolia/36076)

## Quick Start

On this branch, prepare [CrabGen's Java 26.3 data](CRABGEN.md) for normal Overworld generation with structures disabled.

**Requirements:** Stable Rust & Cargo. JDK 25 is only needed to build the initial Minecraft registry snapshots, run Java parity checks, or host plugins.

```sh
scripts/start-rustolia.sh
```

This prepares the local registry snapshots under `target/registry/`, builds Rustolia in release mode, and starts a server in `Rustolia-server/` (pass a directory as the first argument to use another location).

Run `./rustolia` from the server directory, or use `rustolia server [dir]` to select it explicitly. Rustolia creates `plugins/` and starts the JVM host when it finds plugin JARs there. Use `--plugins <jar-or-dir>...` to select the inputs, `--no-plugins` for native startup, or `preflight-plugins <path>...` to check JARs without starting a server.

For a standalone installation, place the registry, gameplay, and terrain snapshots under `data/` beside the binary. For plugins, also install JDK 25 and place `launch.sh`, the `rustolia_jvm` shared library, and the host runtime JARs under `plugin-host/`. The launcher also accepts dependency JARs under `plugin-host/lib/` and an optional `plugin-host/jvm.args`. Set `RUSTOLIA_DATA_DIR` or `RUSTOLIA_PLUGIN_HOST_DIR` to override these locations.

A compatible Java 26.3 world opens directly under its configured `level-name`. Rustolia holds its `session.lock` while the server runs and saves supported chunk and player edits in place.

## Verification

```sh
scripts/check-rustolia.sh          # Native formatting, Clippy, inventory, and tests
scripts/check-rustolia.sh --java   # Full parity suite including Canvas/JVM checks
```

## Documentation & License

- [PORTING.md](PORTING.md) — Active porting status and workflow
- [PORTING-REFERENCE.md](PORTING-REFERENCE.md) — Release gates and Canvas parity reference
- [LICENSE](LICENSE) — GNU General Public License v3.0 (derived from upstream CanvasMC / Folia / Paper)
