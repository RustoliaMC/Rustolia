# Rustolia and Pumpkin on Java 26.3

These are small, local comparisons of working features. The server reference for correctness remains [Canvas](../../PORTING.md). The optional comparison uses [Pumpkin at 417e282](https://github.com/Pumpkin-MC/Pumpkin/tree/417e282b3db96b26c26622503dfca7a7f21986ae) for its [Java 26.3 protocol](https://github.com/Pumpkin-MC/Pumpkin/blob/417e282b3db96b26c26622503dfca7a7f21986ae/crates/pumpkin-data/src/generated/packet.rs#L1-L6). Rustolia's [block and crystal explosions](../../src/play/world/farming/blast.rs) adapt the ray walk and drop merging from [Pumpkin's explosion module](https://github.com/Pumpkin-MC/Pumpkin/blob/417e282b3db96b26c26622503dfca7a7f21986ae/crates/pumpkin-core/src/world/explosion.rs) by the Pumpkin contributors ([GPL-3.0](../../LICENSE)). The adaptation uses Rustolia's region snapshots, loot tables and plugin callbacks. Pumpkin remains a separate build for these comparisons. The measurements below predate that adaptation.

## What changed

* Pumpkin's [listener](https://github.com/Pumpkin-MC/Pumpkin/blob/417e282b3db96b26c26622503dfca7a7f21986ae/crates/pumpkin-core/src/lib.rs#L640-L657) waits for TCP readiness with Tokio. Our workers used to sleep for five milliseconds after finding an empty socket queue. [One worker now waits for readiness](../../src/status/service.rs) with Mio, checks the backlog and releases the listener before reading from the client. Shutdown wakes the listener and interrupts active reads.
* Pumpkin's [outbound writer](https://github.com/Pumpkin-MC/Pumpkin/blob/417e282b3db96b26c26622503dfca7a7f21986ae/crates/pumpkin-core/src/net/java/outgoing.rs) can group frames up to a flush boundary. Rustolia can go further for its fixed registry snapshot. [Configuration](../../src/protocol/configuration.rs) encodes and compresses two immutable buffers when the server starts. Each connection still runs its own pack selection, finish acknowledgement and encryption. Custom packs would require separate buffers for each negotiated result.
* Pumpkin's [NBT compounds](https://github.com/Pumpkin-MC/Pumpkin/blob/417e282b3db96b26c26622503dfca7a7f21986ae/crates/pumpkin-nbt/src/compound.rs) use hash maps. [Rustolia](../../src/nbt.rs) keeps insertion order, scans small compounds and adds a lookup index above eight keys. The [string decoder](../../src/nbt/string.rs) specializes short ASCII identifiers while retaining modified UTF-8 behavior and UTF-16 code units.
* The [Pumpkin tick loop](https://github.com/Pumpkin-MC/Pumpkin/blob/417e282b3db96b26c26622503dfca7a7f21986ae/crates/pumpkin-core/src/server/mod.rs#L1527-L1565) coordinates a simulation pool. Its [player queue](https://github.com/Pumpkin-MC/Pumpkin/blob/417e282b3db96b26c26622503dfca7a7f21986ae/crates/pumpkin-core/src/entity/player.rs#L3275-L3314) drains inbound work during ticks. Rustolia keeps independent Folia region deadlines. A [connection worker](../../src/play/game.rs) handles the diagnostic ping directly. Game state changes must still pass ownership checks.
* Pumpkin tracks [chunk dependencies](https://github.com/Pumpkin-MC/Pumpkin/blob/417e282b3db96b26c26622503dfca7a7f21986ae/crates/pumpkin-world/src/chunk_system/dag.rs) by position and stage. We changed [light delivery](../../src/play/game/light.rs) to share a batch across identical views, invalidate it when any neighbor snapshot changes and encode layers without copying complete chunks. The single-client tests below predate this change. The four-client join experiment includes it.

## TCP results

| Operation in µs, median / p95 | Rustolia before | Rustolia updated | Pumpkin |
| --- | ---: | ---: | ---: |
| Status and ping | 760.12 / 3,820.26 | 18.81 / 32.39 | 25.66 / 49.22 |
| Offline login | 47.95 / 2,206.17 | 16.11 / 26.84 | 20.05 / 40.90 |
| Through configuration finish | 2,199.95 / 3,727.77 | 134.69 / 191.63 | 2,316.71 / 3,144.05 |
| In-world diagnostic ping | 64.06 / 88.13 | 45.29 / 76.61 | 25,290.36 / 48,484.52 |

Rustolia's most conclusive improvements are within its own builds. Both sent 37,572 bytes through configuration, and the median fell from 2.20 ms to 0.135 ms. Pumpkin sent 74,001–74,186 bytes for the same request. Login and in-world ping responses were the same size across builds. Status and pong totaled 174 bytes on Rustolia and 190 on Pumpkin. Byte counts omit the outer frame length prefixes.

Each entry gives the median of six round medians followed by the median of the six round p95 values. Lower is faster. [Round results](loopback.csv) retain sample counts, response sizes and p99. All six orders of the three builds were used, with a fresh server and disposable directory for each run. The original Rustolia binary was built locally before these optimizations. The second includes the listener, NBT and configuration changes. Development continued between builds, so the comparison cannot isolate a single change.

[The client](loopback.py) uses IPv4 loopback, protocol 777, offline profiles, TCP_NODELAY, compression threshold 256, a view distance of two and a four-player limit. One client is active at a time. Startup, shutdown and 25 warmups per operation are excluded.

* Status runs from creating a socket to receiving the matching pong after the status JSON. Login ends at a validated login success with the expected offline UUID. Each has 500 samples per round.
* Configuration includes login, client information, declining known packs and receipt of all 32 registry frames, tags and finish. Each round uses 50 connections. The timer includes reading frames and identifying packet IDs. The client checks the compressed lengths after timing. These checks do not establish that two servers send equivalent registry contents.
* In play, a client confirms position, acknowledges chunk batches, receives at least nine distinct chunks and reports loaded. After a two-second settling period and warmups, 100 sequential ping requests per round use a seeded 5–55 ms delay to vary their phase within a tick. The timer measures request to echoed token on the existing socket. Rustolia serves a flat fixture and Pumpkin generates its default world with a fixed seed. Neither initial terrain generation nor a block edit is timed.

The different ping paths make this a measure of responsiveness to that specific packet. It does not predict gameplay tick rate. The fixed registry snapshot also gives Rustolia less work per connection. No online authentication, network distance, plugin load, client rendering, sustained player count or full Canvas workload was measured.

## Joining the same area

[Four clients](views.py) join in order and remain connected at spawn. This experiment identified a delay on repeat joins. Even when all chunks were already visible to another player, Rustolia prepared a new view and waited for the next owner tick. [Connections with the same center](../../src/play/world.rs) now share the live ticket and snapshot handles. A subscriber gets a separate bounded queue before it reads the current chunks. The owner still serializes changes. The final subscriber releases the ticket.

| Build | First join, first chunk / batch in ms | Joins 2–4, first chunk / batch in ms |
| --- | ---: | ---: |
| Rustolia before | 104.47 / 106.63 | 47.37 / 49.53 |
| Rustolia with batched writes and cached chunk frames | 106.13 / 107.58 | 48.08 / 49.59 |
| Rustolia also sharing the active view | 105.78 / 107.85 | 1.01 / 2.43 |
| Pumpkin | 97.12 / 143.02 | 8.27 / 49.09 |

Sharing the view reduced the median repeat join by **95%** in this workload. It did not speed up the first join. Batching reduced write calls in the [framing test](../../src/protocol/outgoing.rs) and made little difference to join times by itself.

[Four rounds](views.csv) used fresh worlds and rotated build order. Each first-join cell gives the median of four observations. Each repeat cell gives the median of twelve. Time starts just before the login request, includes configuration and ends at either receipt of the first chunk or acknowledgement of a batch with at least nine distinct chunks and a confirmed position. The client decodes the compression, packet IDs and chunk coordinates. It does not render the scene. The three Rustolia builds sent the same 25 flat chunks, totaling 5,028 bytes per join before outer length prefixes. Pumpkin sent 9–11 generated chunks totaling 53,202–66,088 bytes. Terrain, packet schedules and amount of data differ, so the strongest evidence comes from the three Rustolia builds. These builds also include ongoing gameplay changes.

## Four players rotating in place

| Median per player over 12 seconds | Rustolia before tracking change | Rustolia after | Pumpkin in second run |
| --- | ---: | ---: | ---: |
| Game clock, ticks/s | 20.000 | 20.000 | 20.000 |
| Peer movement packets | 358 | 714.5 | 717 |
| Peer movement bytes | 23,270 | 3,734 | 3,585 |

The [first run](before-players.csv) exposed a difference worth investigating. Rustolia was sending a full teleport on each rotation and omitted the separate head turn. We implemented [Canvas's relative updates](../tracking/) in Rust and checked the encoded packets against the pinned Java server. In the [second run](after-players.csv) the median player received **84% fewer movement bytes** despite receiving nearly twice as many packets. Pumpkin still sent slightly fewer bytes. The builds in this experiment include changes made after the single-client measurements above.

[Four clients](players.py) join a fresh server and wait three seconds after the last initial chunk batch. Each sends a rotation and a numbered ping ten times a second, staggered by 25 ms between clients. The harness checks that all 960 pongs per build arrive in order over two rounds, with server order reversed in round two. Each cell above takes the median of eight observations. Byte counts include the compression indicator and exclude the outer frame length. They count remote position, rotation, head and teleport updates only. The raw results include each player's median and p95 ping time. The same scheduling difference as the single-client run applies, with the periodic requests sampling a narrow part of each tick.

The rate is the change in game time divided by elapsed receiver time between the first and last time packets. The measurements ranged from 19.998 to 20.003 ticks/s. Both servers kept up with this small workload. It cannot measure spare capacity, individual tick delays, world generation speed or sustained throughput in busy regions.

## Block edits in Rustolia

[The probe](edits.py) places stone at a fixed location, then times 32
alternating replacements. Each sample runs from sending the command to
receiving its acknowledgement after the block update. Each row below
uses the median of the round medians. Build and material order alternate
between rounds. CPU time covers the entire server process, including
startup, login and shutdown.

| Change | Alternating with stone | Edit time before → after, ms | Process CPU before → after, ms |
| --- | --- | ---: | ---: |
| Skip unchanged light inputs | Dirt | 99.91 → 99.98 | 190.7 → 131.1 |
| Skip unchanged light inputs | Glowstone | 100.01 → 99.88 | 212.9 → 260.4 |
| Queue the completed write on the region owner | Dirt | 99.98 → 49.95 | 147.1 → 145.9 |
| Queue the completed write on the region owner | Glowstone | 99.82 → 49.88 | 279.9 → 249.8 |

In [four rounds](edits-light.csv), avoiding a light calculation for
equivalent blocks reduced CPU time in the dirt case. The glowstone case
used more CPU. These builds also differ in storage code, so the figures
cannot isolate the cost of the light check. The next experiment handed the
completed write back to the owning region without waiting for its next tick.
Only [two full rounds](edits-commit.csv) finished before the benchmark
stopped. Both materials saved about one 50 ms tick in this workload.
Each run produced zero light packets for dirt and 192 for glowstone.

## Item merges in Rustolia

[The merge benchmark](../../examples/item_merges.rs) compares the previous ordered scan with the [current implementation](../../src/drops/merge.rs) on the same one-item stacks. Each stack is due for a merge check. At 1,024 spread-out stacks the median pass fell from 7,446.83 to 108.39 µs. At 32 stacks in one pile it rose from 1.50 to 2.36 µs. The new path uses a spatial index for at least 64 stacks and retains an ordered scan for crowded cells. [All nine layouts](item-merges.csv) check surviving IDs and counts for both algorithms before reporting the median of eleven measured passes, after two warmups. This measures one operation in isolation.

## Binary NBT

| Fixture | Bytes | Rustolia decode / round trip, µs | Pumpkin decode / round trip, µs |
| --- | ---: | ---: | ---: |
| Player inventory | 1,943 | 7.201 / 8.983 | 10.506 / 12.148 |
| Wide compound | 3,990 | 21.569 / 23.732 | 18.557 / 21.737 |
| Flat chunk | 6,752 | 11.342 / 14.985 | 14.527 / 17.656 |
| Lit chunk | 43,499 | 15.296 / 21.908 | 23.046 / 28.644 |

Pumpkin was faster on the wide compound. Rustolia was faster on the inventory and both chunk fixtures. [These numbers](nbt.csv) come from the standalone Cargo comparison. A separate pair of runs linked the same harness to the [original](nbt-before.csv) and [updated](nbt-after.csv) server libraries. For example, inventory decode fell from 13.10 to 6.74 µs in that pair.

[The harness](nbt.rs) runs the same named, uncompressed NBT through both libraries and cross-decodes their output before timing. It alternates the order of the libraries, discards two warmup batches and reports the median time per operation across ten measured batches. The player has 36 occupied slots, the wide compound has 256 integer fields and the two chunks use the same flat terrain with different light data. File I/O, region compression and storage durability are outside this measurement.

## Repeat

The recorded run used Linux x86-64, Ryzen 9 9900X, 32 GB RAM, Rust 1.100.1 and Python 3.12.3 on a shared desktop. Background work included Java tests. Expect variation, especially in tail latency. The network comparison used release builds with 16 codegen units and no explicit whole-program LTO. This overrides Pumpkin's normal fat LTO release profile. Its build used one job to limit peak memory.

First generate the [Rustolia play inputs](../../README.md#try-a-disposable-world). From the repository root, use Python 3.11 or later and a separate, clean checkout for the optional comparison.

```sh
mkdir -p target/comparison
git clone https://github.com/Pumpkin-MC/Pumpkin.git target/comparison/Pumpkin
git -C target/comparison/Pumpkin checkout --detach 417e282b3db96b26c26622503dfca7a7f21986ae
cargo build --locked --release
(
  cd target/comparison/Pumpkin
  CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
    cargo build --locked --release -j 1 -p pumpkin
)
python3 parity/perf/loopback.py --rounds 6 --samples 500 --play-pings 100 \
  --pumpkin target/comparison/Pumpkin/target/release/pumpkin > target/comparison/current.csv
python3 parity/perf/summarize.py < target/comparison/current.csv
python3 -B parity/perf/players.py --rounds 2 --seconds 12 \
  --pumpkin target/comparison/Pumpkin/target/release/pumpkin > target/comparison/players.csv
python3 -B parity/perf/views.py --rounds 4 \
  --pumpkin target/comparison/Pumpkin/target/release/pumpkin > target/comparison/views-current.csv
cargo run --locked --release --example item_merges
python3 parity/perf/compare-nbt.py target/comparison/Pumpkin
```

Omit `--pumpkin` to run only Rustolia. For `loopback.py` or `views.py`, use `--before /path/to/previous/rustolia` for a saved baseline binary compatible with the same snapshots. Use `--batched` with `views.py` to include an intermediate build. The historical binaries are local build artifacts. The optional NBT command generates its own Cargo package under `target/comparison/nbt`. Server tests bind to loopback, disable Pumpkin telemetry and updates, and remove only their own temporary worlds.
