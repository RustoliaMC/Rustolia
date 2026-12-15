# Comparing location deadlines

The Rust tests run with `cargo test --locked --test scheduler --test scheduler_parity`.
With the Canvas patches applied and JDK 25 on `PATH`, run the comparison with

```sh
cargo test --locked --test scheduler_parity -- --ignored
```

[LocationTrace.java](LocationTrace.java) drives a Canvas `TickThreadRunner`
and off-thread producers. It runs the compiled `RegionizedTaskQueue` and
`FoliaRegionScheduler` in the order used by `MinecraftServer.tickServer`.
`CraftServer.isOwnedByCurrentRegion` uses the real thread and regionizer.
The fixture supplies an enabled plugin, a mocked level and ticket manager,
and a single region's storage for the scheduler.

[The comparison](../../tests/scheduler_parity.rs) checks 21 events over five
ticks. High-priority tick work schedules a repeating and a one-shot callback.
Chunk work targets the same future tick as the repeat. A separate producer
submits after the queue snapshots its drain budget. The trace checks the
resulting delays, nested submission order, cancellation and handle states.
Java also checks that one location ticket is added and removed at the
negative section origin. Rust checks that the origin is unloaded by tick five.

The fixture controls phase order and leaves out player packets and game
simulation. It compares one section and makes no ordering claim across
sections. The Rust worker stays overdue to avoid running intermediate work
between these ticks. [Separate Rust tests](../../tests/scheduler.rs) check
off-owner delivery after a split and cancellation before installation.

A bounded Rust run can also be resumed after a caught panic. The
[recovery tests](../../tests/scheduler.rs) interrupt the queue drain
before the location phase. Pending and newly submitted tasks keep their
relative delays through resumption and merging. This is a Rust recovery
check. The Canvas tick scheduler shuts down after a tick failure.
