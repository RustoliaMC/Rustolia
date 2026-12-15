# Potion effect parity

The drink resolver reads the vanilla [brewing](../brewing/README.md) and [consumption](../consumption/README.md) snapshots. Once both files and the registry snapshot exist, run

```
cargo test --locked --test effects --test effects_parity -- --include-ignored
cargo test --locked --test armor_parity -- --ignored
cargo test --locked --test play_parity canvas_drinks -- --ignored
```

The timing fixture runs two replacement chains through Canvas `MobEffectInstance.update` and `tickServer`, with 3,216 ticks total. It checks active and hidden durations, finite and infinite effects, ambient, particle, icon and blend flags, periodic refresh, downgrades, removal, Java NBT and clientbound packet bytes. It also verifies 106 attribute updates for Speed, Slowness, Luck, Unluck, Haste, Mining Fatigue, Jump Boost and Absorption, 4,626 regeneration and poison timing checks and four instant amounts using `applyEffectTick` on an ordinary player. Seven Hunger amplifiers and 28 absorption metadata and depletion checks cover food effects. The armor comparison exercises Resistance and Absorption alongside real damage modifiers and armor wear.

The socket test cancels and retries Fire Resistance, drinks Instant Health II from the offhand, checks both glass bottles, restarts, and checks that the client receives the remaining duration before milk clears it. Effects advance with player ticks and disappear after death. Milk returns the empty bucket in survival.

The resolver accepts all 46 vanilla potion holders. This count measures recognized
contents. Some effect consequences still need implementation. [Crafted
stews](../crafting/README.md#suspicious-stew-and-tipped-arrows) share the timed
effect store. Unknown active effects and additional saved tags prevent live
profile editing.

## Splash and lingering potions

[EffectsTrace](EffectsTrace.java) compares the 46 holders at eleven splash
intensities and at the cloud scale. It also checks 48 combinations of Strength,
Weakness and base attack damage, plus Infested hurt rolls in ordinary and
Peaceful difficulty. The player comparison checks the pinned death path,
where ordinary player death skips the killed-entity removal callbacks.

[CloudTrace](CloudTrace.java) compares 1,294 ticks, 132 scans and 15 doses.
A normal lingering throw starts at radius 3. The cloud waits 10 ticks and
checks nearby targets every five ticks. Each dose reduces the radius by
0.5 and blocks a repeat for that entity for 20 ticks. Active clouds shrink
each tick, while inactive Java ticks only age the cloud. The native world
ticks clouds in entity-ticking chunks. Two reloads check the saved age and
radius and the reset of runtime victim identities. Water and empty potions
produce no cloud by default.

```sh
cargo test --locked --lib -- --include-ignored lingering_cloud splash_ mob_effect infested_
cargo test --locked --test play_parity -- --ignored canvas_splash_ canvas_lingering_
```

[Mob doses](../../src/play/world/mobs/splash.rs) handle undead healing
inversion, magic resistance, immunity, timed effects and XP on death.
The checkpoint restores hidden effect chains and absorption. [Observers](../../src/play/game/mobs/effects.rs)
receive supported mob effect metadata and attributes. When a cloud can
reach both players and mobs, Rust visits the player list first. This can
change who receives the last dose. Custom potion contents, edited cloud
parameters, some targeting behavior and full
Bukkit entity handles remain incomplete.

## Active effects and mob removal

All 40 registered effects have identifiers and both ambient and ordinary
particle encodings. The [timing replay](../../src/effects/levitation.rs)
checks 1,792 Levitation cases and 4,096 timed instant effects. The
[command scenario](../commands/#status-effects) exercises players with
different active layers. Mining speed and attack speed use separate rules.

Weaving, Oozing and Wind Charged run on eligible mob deaths in native
loaded chunks. The [wind comparison](../../src/play/world/mobs/wind.rs)
checks ray selection, exposure and velocity. The [owner tests](../../src/play/world/mobs/oozing.rs)
check slime counts, spawn vetoes and splits. Raid Omen can retain and
consume its position. Raids and village rewards remain open.
