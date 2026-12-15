# Comparing server.properties

Run `cargo test --locked --test properties` for the Rust regressions. For the
differential test, use JDK 25 and a checkout with the Canvas patches applied,
then run `cargo test --locked --test properties_parity -- --ignored`.

[PropertiesTrace.java](PropertiesTrace.java) reads the same fixtures as Rust
through the patched `Settings.loadFromFile` and `DedicatedServerProperties`.
It compares all 70 default keys, normalized values, unknown data, invalid
configurations and selected derived fields. The Java reader also consumes a
file written by Rust with escaped delimiters, whitespace and line breaks.
The probe checks the generated management secret's format in memory and
replaces it before reporting results. It ignores random world seeds when no
seed is specified. Test files use only explicitly blank or absent secrets.

The Rust writer intentionally omits volatile comments and uses a temporary
file in the same directory. It rejects links, special files and read-only
destinations. Missing files load defaults. Other I/O errors and isolated
UTF-16 surrogate escapes are reported to avoid silently rewriting damaged
input. Numeric parsing accepts ASCII decimal digits. Java also accepts
additional Unicode decimal digits.

The comparison uses the default JVM flags. The configuration records the
requested sync-write setting separately from Paper's disabled default.
Resource pack prompt components, URL-derived UUIDs and pack activation
belong to the runtime resource pack layer. Generator settings use serde_json
with insertion order and arbitrary precision enabled. JSON depth limits and
number spelling, especially exponents, may differ from Gson. This probe
does not create worlds, start a server or modify a user's configuration.
