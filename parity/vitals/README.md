# Food and landing comparisons

Run `cargo test --locked --test vitals_parity -- --ignored` after
`./gradlew applyAllPatches` with JDK 25. The test runs the actual Canvas
`FoodData.tick` on four difficulties, with natural regeneration on and off.
It compares health, food, saturation, exhaustion, tick timer and starvation
damage after every tick of 72 scenarios.

The fixture supplies a mock player and level with default regeneration
exhaustion, no event cancellation and a 20-point health cap. It also invokes
`LivingEntity.calculateFallDamage` with default attributes for 52 landings.
The [socket tests](../play/) cover packet decoding and persistence on the
Rust server. Damage modifiers from effects, armor and plugins remain open.
