# Player list latency

With JDK 25 and the applied Canvas patches, run the following tests.

```sh
cargo test --locked --lib roster::player_list -- --include-ignored
cargo test --locked --test play_parity canvas_player_latency -- --ignored
```

[PlayerListTrace](PlayerListTrace.java) calls the pinned server's real
`PlayerList.tick`, bucket insertion and removal methods. The global thread
check returns true. Mock players can see one another and expose a known
latency on each tick. The fixture compares target order and the encoded
`UPDATE_LATENCY` bytes for 22 deliveries over 1,252 ticks, including a
negative UUID hash, bucket collisions, removal and rejoining.

The default path updates every 601 global ticks. With
`networking.alternative-player-list-tick` enabled, Canvas selects one
bucket per global tick. Each profile's bucket is its Java UUID hash modulo
`networking.player-info-send-interval`, with a nonnegative remainder.
The fixture sets the period to seven before the Java class is initialized.

The [socket test](../../tests/play_parity.rs) instead sets a five-tick
period. The Java client holds the first challenge until the second arrives
and verifies that the list reflects the round trip after both replies.

Rustolia registers a player when its first pose reaches the owner.
All visible viewers currently share one payload. The connection holds at
most one undelivered sample. Per-viewer hiding, live configuration changes
and delivery to stalled connections need further coverage.
