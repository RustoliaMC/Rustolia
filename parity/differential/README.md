# Differential verification

`scripts/diff-verify-canvas.sh` checks Rustolia's behavior against pinned
Canvas `0cb80d2c` (Minecraft Java 26.3, protocol 777).

## What is tested

The `parity_harness` module in the `rustolia` crate covers seven domains:

| Domain | Focus |
| --- | --- |
| `combat` | damage, armor, knockback, effects |
| `blocks` | placement, breaking, block state rules |
| `entities` | spawning, attributes, AI and tracking |
| `items` | item use, crafting, enchanting |
| `redstone` | power propagation and update order |
| `commands` | parsing and command output |
| `world_and_canvas` | world generation and Canvas-specific behavior |

Standalone mode also runs the `rustolia-entity-models`,
`rustolia-world-models`, `rustolia-compat-models` and `rustolia-jvm` library
suites.

## Standalone regression run

```sh
./scripts/diff-verify-canvas.sh                  # same as --standalone
./scripts/diff-verify-canvas.sh --json report.json
```

Prints a pass/fail line per suite and exits non-zero if any suite fails.
`--json` writes the same results as a machine-readable report.

## Live side-by-side run

```sh
./scripts/diff-verify-canvas.sh --canvas-jar <path> --rustolia-bin <path>
```

Both servers run in temporary directories with identical `server.properties`
(free ports, `online-mode=false`, `level-seed=123456789`, `eula=true`).
Each server must print its `Done (` line, then receives the same console script:
`seed`, `difficulty`, `gamerule doDaylightCycle`, `datapack list`, `save-all`,
`stop`. The runner then prints a side-by-side table of the normalized responses.

It exits non-zero if either server fails to start, hangs, or exits with a
non-zero code, or if the normalized responses differ. Use `--timeout <seconds>`
to change the 180 second limit. Temporary directories are removed on exit.

Requires `java`, `python3` and `mkfifo` for live mode.
