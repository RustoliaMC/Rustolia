# Vanilla consumables

Use JDK 25 and patched Canvas sources. Generate the [registry](../registry/README.md)
first, then run these commands from the project root.

```sh
./gradlew --no-configuration-cache -I parity/consumption/trace.gradle :canvas-server:rustoliaConsumptionDump
cargo test --locked --test consumption --test consumption_parity -- --include-ignored
cargo test --locked --test play_parity canvas_food_effects -- --ignored
```

The loader uses `target/registry/consumption.json`, containing component values
for 43 vanilla consumables. Format 2 exports the single vanilla apply,
remove or clear action for each supported stack, including probabilities.
The resolver accepts all 43 default stacks. [Chorus fruit](../chorus/README.md)
uses a dedicated random teleport and cooldown handler. A plain ominous
bottle applies Bad Omen I for 120,000 ticks, then plays its disposal sound. The eligibility checks use the current food
level, creative abilities and the always-edible flag. All 17 [crafted
suspicious stews](../crafting/README.md#suspicious-stew-and-tipped-arrows)
apply the flower effect before nutrition and leave a bowl in survival.
Custom potion effects and multi-effect stews remain unsupported.

The [bottle comparison](../../tests/consumption_parity.rs) checks the listener
order, packet payloads, hidden layer under a stronger effect and client
prediction removal on cancellation. It uses controlled player state. A
[loopback peer](../play/) drinks from the offhand, rejoins with Bad Omen
and clears it with milk. Custom amplifiers, village raids and trial spawner
conversions remain open.

The Java comparison runs the actual consume-start check, timed effect cadence,
FoodData calculation, stack consumption and container conversion against a
player with isolated state. It compares both hand flags using the Java
entity data serializer and checks the effects and random stream of 576
seeded calls to the nine supported on-consume operations. The socket test
checks an enchanted golden apple, pufferfish and a honey bottle, including
the remaining absorption points, Hunger exhaustion and removal of Poison.
See [effects](../effects/README.md) for persistence and brewing coverage. The Rust-only tests cover cancellation, the Paper
elapsed-time threshold and invalid snapshot handling.
