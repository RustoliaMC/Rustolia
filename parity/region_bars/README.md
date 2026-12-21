# Region resource bars and scheduler warnings

## Player controls

`/regionbar`, `/canvas:regionbar` and `/canvas regionbar` share the same
arguments. Omitting placement toggles the selected bar. Supplying placement
changes the layout and leaves the enabled flag alone.

```text
/regionbar tps_bar
/canvas:regionbar tps_bar @s action_bar
/canvas regionbar ram_bar Alex boss_bar
```

Players can target themselves by default, an online name, `@s` or `@a`.
The console requires an online name or `@a`. Dedicated players need level 3 or an explicit
`canvas.command.regionbar` grant. At lower levels the permission provider
runs on the player owner at join and for command and completion checks.
Changing a grant can refresh the command tree without polling that provider
on every tick.

Both preferences start disabled with boss placement. Player data stores
`TpsBar` and `RamBar` compounds. Defaults are omitted inside each compound.
An enabled entry writes `enabled` as byte 1 and action placement writes
`placement` as `ACTION_BAR`. Disabling a bar preserves its placement.
The `region-bars` section in `config/canvas-worlds.yml` gates updates with
`enable-tps-bar` and `enable-ram-bar`, both true by default.

## Display and measurements

TPS uses a blue progress bar and RAM uses green. A new boss display starts
with `Waiting for region update...` at zero. Later shows get a fresh UUID
from a namespace reserved from plugin packets and retain the previous title
and progress. Changes send the name before progress. Disabling, switching to
action text, reloading a world with the bar disabled, or leaving a dimension
removes a visible boss display without waiting for the next report.
Action text is refreshed even when unchanged. TPS is processed before RAM,
so two action bars share the same client line.

| World option | Supported substitutions | Progress |
| --- | --- | --- |
| `tps-bar-format` | `<tps>` and `<mspt>` with two decimals, `<util>` with one decimal and a percent sign, `<players>` as an integer | Region utilization |
| `ram-bar-format` | `<used>` and `<xmx>` in MiB, `<percent>` without a percent sign, all with one decimal | Used divided by maximum, clamped to 0–1 |

Blank formats use the Canvas defaults. Lowercase legacy tokens such as
`%players%` and `%percent%` work too. Static text is parsed independently
on each side of a placeholder. The formatter uses US decimal symbols,
common MiniMessage styles and gradients. Adventure tags such as rainbow
and transition are still unsupported.
The TPS colors follow the configured tick rate. Sprinting changes all four
dynamic TPS fields to light purple.

The region owner advances the display deadline on the first due tick,
setting it one second ahead even when nobody is subscribed. A stall
skips missed intervals. The destination keeps its cadence on a merge and
new split regions start immediately due. Each login keeps one unread sample.
Changing subscription or moving owners clears stale readings. Connections
format and send the data outside the region tick.

The five-second report includes the elapsed portion of the current tick.
Completed tick costs include intermediate jobs for MSPT. Utilization counts
time spent in ticks inside the wall-clock window. The player count covers
the region, including players with no display enabled.

Canvas reads JVM heap usage and maximum heap. Rustolia's Linux display uses
process `VmRSS` and the smallest visible ceiling among `MemTotal`, the soft
address-space limit and cgroup v1 or v2 memory limits including ancestors.
The ceiling can cover sibling processes and page cache. Reads and failures
are cached process-wide for one second. Unavailable samples and non-Linux
systems display `RAM: N/A` with zero progress.

## Overload diagnostics

`region-scheduler.overloaded-log-millis` in `config/canvas-server.yml`
defaults to 5000 and must be positive. Each global or region tick compares
its start against its own previous end plus the normal period, even during
a sprint. The first tick has no prior deadline. A delay at or above the
threshold emits a warning to standard error on every qualifying tick.
Global warnings identify the global tick. Regional warnings include the
center chunk when available and the level name `overworld`. The reported
delay is the full deadline miss, rounded to two decimals after unit selection.

## Checks

`cargo test --lib canvas_runtime::threadedregions::world` runs native checks
for representative Canvas TPS text and exact progress bits, including
half-even rounding, grouping, overload progress, and a non-default tick rate.
It also checks RAM text and progress with fixed memory inputs.

With JDK 25 and the patched Canvas sources assembled, run from the repository root.

```sh
cargo test --locked --lib -- --include-ignored region_bar regionbar region_metrics overload
cargo test --locked --test commands_parity -- --ignored
cargo test --locked --test live_operations_integration regionbar_commands_deliver_protocol_777_updates_and_reload_cleanup
cargo test --locked --test play_parity canvas_regionbar_toggles_placement_and_custom_formats_survive_restart -- --ignored
```

`RegionBarTrace.java` calls both Canvas `buildComponent` implementations.
Rust compares styled title text and exact progress bits for 16
controlled TPS samples and three real JVM heap readings. The socket test
checks all three command spellings, custom labels, switching placement,
restart and disabling. Separate native checks cover lower-level grants,
saved fields, owner changes, cadence, memory limits and warning boundaries.
