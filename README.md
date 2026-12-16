# Rustolia

Rustolia is a native Rust implementation of the region-threaded [CanvasMC](https://github.com/CraftCanvasMC/Canvas) server for Minecraft Java 26.3 (protocol 777), with an optional JVM sidecar for running Folia and Paper plugins.

[![License: GPL-3.0](https://img.shields.io/badge/License-GPLv3-blue.svg)](LICENSE)
[![bStats](https://bstats.org/signatures/server-implementation/Rustolia.svg)](https://bstats.org/plugin/server-implementation/Rustolia/36076)

## Quick Start

**Requirements:** Stable Rust & Cargo. JDK 25 is only needed to build the initial Minecraft registry snapshots, run Java parity checks, or host plugins via `--plugins`.

```sh
scripts/start-rustolia.sh
```

This prepares the local registry snapshots under `target/registry/`, builds Rustolia in release mode, and starts a server in `Rustolia-server/` (pass a directory as the first argument to use another location).

Once snapshots are prepared, Rustolia runs standalone with zero JVMs:

```sh
cargo run --locked --release -- server [dir]
```

Pass `--plugins <jar-or-dir>...` to enable the optional JVM plugin host, or `preflight-plugins <path>...` to validate plugin JARs without starting a server.

## Verification

```sh
scripts/check-rustolia.sh          # Native formatting, Clippy, inventory, and tests
scripts/check-rustolia.sh --java   # Full parity suite including Canvas/JVM checks
```

## Documentation & License

- [PORTING.md](PORTING.md) — Active porting status and workflow
- [PORTING-REFERENCE.md](PORTING-REFERENCE.md) — Release gates and Canvas parity reference
- [LICENSE](LICENSE) — GNU General Public License v3.0 (derived from upstream CanvasMC / Folia / Paper)
