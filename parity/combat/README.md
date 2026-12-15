# Melee combat

Use two survival players in the same loaded region. Enable the `pvp`
game rule, create a team and have both players join it. With
`/team modify Duel friendlyFire false`, direct attacks between members
should leave health unchanged. Enable friendly fire and repeat with a
charged hit. To watch the result, create a [kill objective](../scoreboard/#kill-credit)
and display it on the sidebar.

## From an attack to a saved result

The [attacking connection](../../src/play/game/attack.rs) samples the held
item, charge, pose and effects. Each [request](../../src/play/roster/combat.rs)
binds a pair of login IDs and region owners to that contact. The target
connection checks its current hitbox, mode, team and game rule. An unclaimed
offer expires after half a second. Each connection can process incoming
hits while it waits for its own result. Tick workers do not wait for
another connection's receipt.

[Damage](../../src/play/game/life.rs) goes through cooldown, blocking,
equipment, status effects, absorption, death and score updates. On a
successful sweep, the accepted primary body determines which nearby
players and mobs can be hit. Secondary contacts exclude allies, use
strict overlap and distance checks and cannot trigger a second sweep.

| Setting | Behavior exercised |
| --- | --- |
| `networking.flush-location-while-knockback` | A direct fresh hit sends the victim's velocity. Enabling the setting also flushes tracking updates to paired observers. |
| `networking.filter-velocity-packet` | Suppresses an extra tracker velocity when the impulse changes. The mandatory motion update still reaches the victim. |
| `combat.imitate-sword-blocking` | Using a sword immediately halves eligible frontal damage. A temporary component appears on the held stack and disappears on release. Reconnecting restores the original stack. |
| `combat.disable-sweeping-edge` | Suppresses secondary hits, sweep sound and particles. The original sweep eligibility still suppresses a strong-hit sound. |

A shield takes five ticks to raise and stops eligible frontal hits.
An axe can disable it for 100 ticks. A successful mace smash sends
motion and a sound, can defer a particle burst until landing and records
an impulse point for fall damage. The [profile](../../src/play/game/profiles.rs)
retains pending landing state and recent player kill credit.

## Reproduce the checks

Use the assembled pinned server, JDK 25 and the registry snapshots from
the [check script](../../scripts/check-rustolia.sh).

```sh
cargo test --locked --lib -- --include-ignored attack:: roster::combat player_kill_credit knockback_ shield_ sword_blocking player_primary_sweep_
cargo test --locked --test play_parity -- --ignored canvas_pvp_ canvas_sword_blocking
cargo test --locked --test plugin_launcher -- --ignored direct_player_attack_veto_damage_edit_and_death_attribution
```

[Rules.java](Rules.java) and the [Rust replay](../../src/play/game/attack/comparison.rs)
compare 16 team decisions, 40 reach decisions and 480 attacks. The attack
rows compare charge and damage as raw float bits, the post-attempt ticker
and ordered sound names. The fixture scripts the victim's acceptance of
damage and keeps movement above the sweep threshold.

The [live clients](../play/LocalClient.java) separately check health,
damage source IDs, scores, shield direction and wear, sword equipment
updates, cooldown recovery and persistence. The [plugin client](../plugins/host/CombatClient.java)
checks pre-attack veto, independent cooldown reset cancellation, damage
editing and a cancelled death with seven health points saved.

## Scope

These cases use the shared scoreboard, supported items and active players
on a single owner. Ordinary combat uses client-driven movement. The mace
liquid reset uses accepted vertical displacement as an estimate of
velocity. Detailed combat history, arbitrary component attributes, custom
damage modifiers, mounts, gliding and complete plugin entity behavior
still need work. These checks cover a subset of the pinned server.

## Thrown items

[ThrownTrace](ThrownTrace.java) uses the pinned projectile classes to compare
26 launches and 218 poses for eggs, snowballs, ender pearls, splash and
lingering potions and experience bottles. The [Rust replay](../../src/thrown/comparison.rs)
checks ten entity and five block contacts, including two previous-position
samples for ender pearls. A missing cell leaves the last verified pose intact.
Snowball and egg knockback have separate Canvas switches, both off by default.

```sh
cargo test --locked --lib -- --include-ignored thrown:: thrown_ short_throws pearl_ xp_bottle_
cargo test --locked --test play_parity -- --ignored canvas_snowballs_and_eggs canvas_ender_pearl canvas_experience_bottle canvas_splash_ canvas_lingering_
cargo test --locked --test plugin_launcher -- --ignored explicit_local_host_uses_folia_dependencies_and_real_tcp
```

The [region tick](../../src/play/world/mobs/thrown.rs) moves a shot between
chunk groups and resolves its impact once. Short-lived terminal snapshots
allow a client to observe a throw that landed between two tracker polls.
Only unresolved flights go into the native mob checkpoint. See the
[loopback cases](../play/#throwing-items) for the client assertions.

The pearl uses the sample before impact. Its connection checks the current
login and sleeping and death state, then runs the teleport callback.
A listener can redirect or veto the transfer. A successful teleport rolls
for an endermite at the origin, clears fall and impulse state and requests
five points of pearl damage. The sound stays at the requested destination.
The motion field in the teleport packet is still zero. A portal crossing
ends the flight because the port cannot yet transfer it to another dimension.

[Ticket checks](../../src/play/world/pearl_tickets.rs) cover deduplicated
windows, renewal after 39 ticks, 40-tick expiry and a relog followed by a
landing beyond the original view. A session can request one new window per
tick. Stored flights use the shooter UUID to find a new login ID. Native
checkpoints do not import Canvas's separate pearl data. Deflections,
other projectile types and unrestricted cross-region impacts remain open.

## Projectile chunk requests

The [region counter](../../src/play/world/mobs/thrown/loading.rs) allows
one more crossing than the configured per-tick maximum because the pinned
code compares before incrementing. Rejected requests count against the
projectile lifetime limit. Listed player throws refresh their tickets every
39 ticks on the chunk diagonal. The pinned Java comparison reads X for
both coordinates, so off-diagonal shots request refresh every tick.

Native pearl checkpoints include suspended owners and preserve other
entities. The logging option reports ticket acquisition and saved flights.
Unloaded geometry can defer movement. Synchronous generation and the
separate Java pearl store are still open.
