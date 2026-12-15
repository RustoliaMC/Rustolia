# Brewing stand parity

Build the registry and consumption snapshots first, then run

```
./gradlew --quiet --console=plain --no-configuration-cache -I parity/brewing/trace.gradle :canvas-server:rustoliaBrewingDump
cargo test --locked --test brewing --test brewing_parity -- --include-ignored
cargo test --locked --lib brewing_owner -- --ignored
cargo test --locked --test play_parity canvas_brewing -- --ignored
```

The exporter resolves Canvas recipe predicates against the configured vanilla registries. The Java trace compares all 2,982 bottle/reagent pairs, 46 component hashes, 2,640 stand ticks, six serialized stands and 20 menu actions. The socket test disconnects during brewing, opens the same world and checks three completed bottles and retained fuel.

The lab supports vanilla potion holder components. Custom colors, inline effects, nonstandard stand inventory components, automation and Bukkit brewing events remain outside this fixture. In-memory stand ticks retain the started ingredient through GUI edits. Loading a stand from disk reconstructs it from the current slot, as in Canvas.
