# Configuration prompts on protocol 777

[ConfigurationTrace.java](ConfigurationTrace.java) runs the assembled Canvas
26.3 configuration listener and both optional tasks. It loads real
`DedicatedServerProperties`, reads the temporary `codeofconduct` directory
through `DedicatedServer.readCodeOfConducts`, and invokes
`ServerConfigurationPacketListenerImpl.addOptionalTasks` after the point where
registry synchronization finishes. It appends the real `JoinWorldTask`.
Mockito supplies the connection, server property lookups, global tick
context and empty plugin dispatcher. The trace bypasses spawn preparation
and Paper's plugin tasks. It captures the actual configuration codecs in
both directions, including disconnects issued by the common listener.

The [Rust test](../../tests/configuration_parity.rs) uses 47 fresh loopback
connections across 15 property sets. In 45 task comparisons the client logs
in, answers the known-pack request, reads 32 synchronized registry packets
and tags, then checks task packet IDs and payloads against Java. One
connection starts the actual `rustolia play` executable on an ephemeral
port with a disposable config root and world. It acknowledges the French
conduct screen, reports successful loading, withholds the final ACK past
one keepalive interval, then accepts the play login. No client downloads a
pack or contacts a session service.

- The two status matrices cover every action for a required and an optional
  pack, with the offered UUID and an unrelated UUID. Accepted and downloaded
  are intermediate states. Only a matching terminal response completes the
  task. The common listener disconnects on a required decline even if the
  UUID differs. Failure to download a required pack still permits joining.
- Property cases include an empty URL, invalid or shortened UUIDs, a UTF-8
  URL-derived UUID, legacy and current hashes, an oversized hash, and
  literal, styled, translated, malformed and partially valid JSON prompts.
- Conduct cases exercise locale matching, English fallback, line endings
  and legacy colors. [Native tests](../../src/protocol/configuration/tasks.rs)
  also exercise the first-file fallback, missing directories, invalid UTF-8
  and, on Unix, escaping links and duplicate languages.
- The Rust socket checks cover disabled compression, thresholds 0 and 256,
  and the default and alternative keepalive paths during a pending pack.
  With no prompts, one client withholds the last byte of its known-pack
  reply until it receives a keepalive. The server must finish that frame
  and accept the outstanding keepalive reply before the play login.
- The other two connections send an unknown challenge ID or answer the
  second challenge first. The test compares both disconnects with the
  pinned listener's `disconnect.timeout` component encoded by the Java
  configuration codec. The [keepalive comparison](../keepalive/README.md)
  covers the Java listener's decisions using a controlled clock.
  [Native socket tests](../../src/protocol/configuration/session.rs) cover
  an ignored reply in alternative mode and shortened finish deadlines
  during an incomplete frame prefix, packet ID or payload.

## Reproduce

Use JDK 25 and the [registry snapshot](../registry/README.md) from this
checkout. Run from the repository root.

```sh
./gradlew applyAllPatches
cargo test --locked --test registry_parity -- --ignored
cargo test --locked --lib protocol::configuration
cargo test --locked --test configuration_parity --test keepalive_parity -- --ignored
```

## Scope

Configured play and terrain read these options from the supplied config
root. With `enable-code-of-conduct=true`, place UTF-8 files named for the
client locale, such as `codeofconduct/en_us.txt`, alongside
`server.properties`. A nonempty `resource-pack` URL enables the pack
offer. The server passes the URL to the client without fetching it.

The [prompt encoder](../../src/protocol/configuration/prompt.rs) handles
text, translations, keybinds, siblings, ordinary colors and styles, fonts
and shadow colors. Click and hover actions, other component types and all
possible partial parse results remain open. The fixture does not verify
plugin callbacks, pack changes in play, real downloads, graphical prompts
or encrypted sessions with prompts. All live sockets poll for keepalives
during configuration. Sending the terminal finish packet stops challenges
and starts a 15-second deadline shared by all remaining reads. Generic
streams retain the original configuration timeout. The live handoff to
play now preserves the last transmission time, both latency averages and
the current latency. It clears pending challenge IDs as in
[Canvas KeepAlive](../../canvas-server/src/minecraft/java/io/papermc/paper/util/KeepAlive.java).
The trace stops at play login and does not compare subsequent latency updates.
