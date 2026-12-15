# Comparing entity scheduling

From the repository root with JDK 25 on `PATH`, run

```sh
./gradlew applyAllPatches
cargo test --locked --test entity_parity -- --ignored
```

[The Gradle init script](trace.gradle) builds the server classes, then compiles
[the driver](EntityTrace.java) and three small fixtures in a separate directory.
Only the probe process places the fixtures ahead of the server on its classpath.
They expose a simulated entity, its CraftEntity wrapper and a mutable ownership
check for TickThread. A plugin proxy answers only `isEnabled()`.

The compiled Canvas `EntityScheduler`, `EntitySchedulerTickList`,
`FoliaEntityScheduler` and their task implementations perform all scheduling,
cancellation and callback dispatch. The trace registers a queue after its first
submission, interrupts a deadline during a transfer, moves to a second tick
list and removes the entity during a repeating callback. The Rust comparison
checks owner and tick numbers, immediate execution, negative delay handling,
callback order, cancellation outcomes, retirement and rejected submissions.

The fixtures do not exercise real teleports, changing dimensions, player removal
or plugin enable and disable events. Rust uses one world and a bounded queue per
simulated entity. Moves take effect on worker release. A move to a different
chunk defers remaining work even if the next owner turns out to be the same
region. Inline execution is available during that entity's own dispatch.
Elsewhere Rust queues work for the next entity tick. Retiring callbacks for
different future deadlines run in tick order in Rust. Java's hash table defines
no stable ordering there, so the trace uses one future deadline.
