# Comparing regional work queues

Run the Rust regressions with `cargo test --locked --test queue`. They cover
bounded drains, concurrent reprioritization during migration, cancellation
before and during execution, and cleanup on shutdown or panic.

For the Java comparison, use a checkout with JDK 25 on `PATH` and the Canvas
patches applied. Generate the patched tree with `./gradlew applyAllPatches` if
needed, then run

```sh
cargo test --locked --test queue_parity -- --ignored
```

[QueueTrace.java](QueueTrace.java) uses the compiled Canvas
`RegionizedTaskQueue` and `ThreadedRegionizer`. The Gradle init script enables
Canvas's existing Mockito test dependency in the driver process. The mock world
provides a regionizer and queues. The mock tick data forwards merge and split
callbacks to the actual queue methods. Chunk holder effects, ticket propagation
and worker notifications are outside this comparison.

The driver queues all nine priorities in reverse order, moves a task back to
its initial priority, cancels work and drains interleaved tick and chunk tasks.
Holding the eastern region while loading a bridge forces the same merge target
on both sides. The trace then removes the bridge, changes a task's priority
after the split and checks which child runs it. Finally a callback submits
more work during a drain with only one available slot. The trace compares
callback order, operation results and terminal priorities.
