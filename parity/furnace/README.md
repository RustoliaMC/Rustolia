# Furnace cooking and menus

Use JDK 25 and patched Canvas sources with the generated
[vanilla registry](../registry/README.md).

```sh
./gradlew --no-configuration-cache -I parity/furnace/trace.gradle :canvas-server:rustoliaFurnaceDump
cargo test --locked --test furnace --test furnace_parity -- --include-ignored
```

The exporter writes `target/registry/furnace.json`. It evaluates the loaded
cooking fuel duration and speed providers in actual furnace, blast furnace
and smoker loot contexts using a mocked server level. There are 347 fuels in
each context, along with 73 smelting, 25 blasting and 9 smoking recipes.

The Java comparison runs 2,625 calls to
`AbstractFurnaceBlockEntity.serverTick`. It verifies all three slots and four
timers after every tick and compares the resulting five block entity saves.
The scenarios exercise refuelling, cooldown, a full result slot, a wet sponge
and lava bucket, and a Paper cook multiplier. The menu trace uses all three
server menu types and compares the clientbound open, data and content packets
after clicks. The tests use normal event outcomes with no listener changes.

Only ordinary inventory stacks and the supported numeric component patches
are accepted. Plugin callbacks, actual hopper scheduling, experience orb
spawning and owner-thread dispatch are responsibilities of the integration.
