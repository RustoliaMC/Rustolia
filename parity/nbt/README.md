# Comparing binary NBT

With JDK 25 on `PATH`, run

```sh
./gradlew applyAllPatches
cargo test --locked --test nbt_parity -- --ignored
```

The trace uses Canvas's compiled `NbtIo`, `NbtAccounter`, `FastNBTParser` and
`FastNBTSerialiser`. It fixes compound iteration order using a LinkedHashMap.
The test compares the emitted bytes, parsed values and precise quota boundaries
for named and anonymous tags, all primitive types, nested mixed lists, empty-key
compounds, NUL, supplementary characters and unpaired UTF-16 surrogates.

Rust preserves floating-point wire bits even where Java's value factory turns
negative zero into positive zero. Rust preserves input key order and replaces
duplicate keys in place. `write_file` reports oversized strings by default.
Use `write_file_with_fallback` only for the server's lossy empty-string behavior.
Complete readers reject trailing bytes. Use a prefix reader for embedded tags.
The byte limit measures Java's heap accounting. Rust additionally caps tag count
and requires the caller to bound decompression before parsing.
