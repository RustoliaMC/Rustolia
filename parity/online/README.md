# Encrypted login and join

The Rust login path accepts a `SessionVerifier` after the protocol handshake.
It verifies a fresh challenge and uses the session authority's profile UUID.
A failed exchange, missing profile, service failure, or invalid identity ends
the login. The Java protocol requires RSA-1024, a signed SHA-1 server hash and
continuous AES-128-CFB8 for all frames after the key response. These legacy
algorithms are specific to Minecraft interoperability. The vendored OpenSSL
build needs a C toolchain, make and Perl.

Run from the repository root with JDK 25 on `PATH`.

```sh
cargo test --locked --lib protocol::online::
./gradlew applyAllPatches
cargo test --locked --test online_parity -- --ignored
```

The Java test generates the [vanilla registry snapshot](../registry/README.md)
if needed. It starts a Rust server on an ephemeral loopback port with a
disposable world. A JVM uses the patched Canvas handshake, login,
configuration and game codecs. Its client computes the server hash with
`Crypt.digestData` and writes it once in the test directory. The Rust fixture
consumes that record to check the login name, peer and hash. No account
credentials or real session service requests are involved.

The client verifies compression at 256 bytes, a synthetic profile including
a property signature, network registry loading, configuration completion,
the game's online flag and the same identity in the player list. It
acknowledges the spawn teleport and receives 25 encrypted chunks.

## Session authority

`MinecraftSessionVerifier::new(prevent_proxy_connections)` follows the
authlib 10.0.77 production discovery flow. The first verification fetches
the production discovery document over HTTPS. Only a configured set of
Minecraft session hosts is accepted. The verifier caches successful
discovery and queries the session endpoint for every login. The request
includes the peer IP only when proxy prevention is enabled. No redirects,
environment proxies or service endpoint overrides are used. Each request
has a five-second timeout, a 16 KiB header limit, and a body limit of
128 KiB for discovery or 2 MiB for verification.

The profile decoder accepts UUIDs in compact or hyphenated form, signed
property records and the legacy property map. It uses the requested
spelling of the player name as authlib does, and rejects conflicting
names, nil UUIDs and properties outside protocol limits. As in the pinned
Canvas login listener, only the profile is forwarded to the client.
Profile actions and texture signature validation are outside this check.

Unit tests use synthetic discovery documents and a loopback HTTPS fixture
with a temporary, test-only trust root. Live production discovery, service
availability, account authentication and signed chat remain unverified.
