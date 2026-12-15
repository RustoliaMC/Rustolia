# Player movement on the wire

Run these tests after applying the Canvas patches with JDK 25.

```sh
cargo test --locked --lib tracking::movement -- --include-ignored
cargo test --locked --test play_parity canvas_players_ -- --ignored
```

[TrackingTrace](TrackingTrace.java) drives Canvas's actual `ServerEntity`
with a mocked player and level. It reads the player type's update interval
and velocity policy, adds an observer, steps 1,400 ticks and captures every
movement packet through the Java play codec. The Rust test checks the
number of packets at each tick, their order and their full contents.

The trace includes negative coordinates, small accumulating steps, head
rotation, an extended idle interval, signed delta limits, overflow and
ground changes. It produces 157 absolute positions, 96 relative steps,
69 rotations, 37 combined updates and 102 head turns. The socket fixture
checks pairing, movement, ground resynchronization, leaving a view and
returning. The separate [four-player run](../perf/) measures traffic.

The fixture supplies linear positions and a head angle equal to body yaw.
It excludes passengers, changing metadata, fall flying and velocity impulses.
Rust stores a baseline per observer. A new observer currently triggers
a forced sync only on that connection. Slow observers can skip samples.

## Dropped items and experience orbs

Run `cargo test --locked --lib tracking::ground -- --include-ignored`
for the two entity types. Each runs 640 ticks with the Canvas velocity
filter disabled and another 640 with it enabled. The fixture compares
all 576 movement and velocity packets in order across 2,560 ticks.
It includes motion stopping, ground changes, bounce resets, relative
coordinate limits, collision precision hints and forced updates.

With `networking.filter-velocity-packet` enabled, the tracker suppresses
orb velocity packets. Items send a changed velocity only on a position
update. A suppressed velocity still advances the comparison baseline.
The Canvas default leaves the filter disabled.

The Java tracker receives scripted samples. Separate [drop](../drops/)
and [experience](../experience/) fixtures exercise parts of the simulation.
A connection that sees several owner ticks at once can merge samples.
A complete comparison of simultaneous collision, fluid, merge and
cross-region movement with Java remains open.
