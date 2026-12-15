# Keepalive comparison

Use JDK 25 with the patches applied and run `cargo test --locked --test keepalive_parity -- --ignored`.

The [Gradle fixture](trace.gradle) extracts `keepConnectionAlive` and `handleKeepAlive` from the assembled server. It substitutes deterministic time, the alternative mode flag and a disconnect reason token. The harness uses the compiled Paper pending queue and latency calculators. Packet holders, send, disconnect, logging and the open connection check are stand-ins.

The Rust test compares 356 observations across both modes. They include one-second transmission boundaries, averaging over more than one minute, unmatched and out-of-order replies, and the two distinct timeout rules. It covers the default 30-second limit on open connections. Listener handoff, platform timing and disconnect plugin events are separate concerns.
