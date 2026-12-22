//! BellBlock.onHit and the owner-local HEARD_BELL_TIME / HIDE behavior.
//! The ring is a transient block event. No brain or bell NBT is written.
use super::*;

const HEAR_RADIUS: f64 = 32.;
const REVEAL_RADIUS: f64 = 48.;
const RESONANCE_DELAY: i64 = 5;
const RESONANCE_LENGTH: i64 = 40;

pub(super) struct Resonance {
    pos: Pos,
    tick: i64,
    audience: Option<Vec<i32>>,
    started: Option<i64>,
}

pub(in crate::play::world::mobs) fn bell_reveals(
    sim: &Simulation,
    chunks: &mut Chunks,
    groups: &[Group],
) -> HashSet<i32> {
    let now = sim.clock.game_time();
    let mut revealed = HashSet::new();
    for key in chunks.ticking_keys().iter().copied() {
        let Some(loaded) = chunks.get_mut(&key) else {
            continue;
        };
        let data = loaded.chunk.read().unwrap();
        loaded.village_sites.resonances.retain_mut(|ring| {
            let [x, y, z] = ring.pos;
            let age = now.saturating_sub(ring.tick);
            if !data
                .block(x, y, z)
                .is_some_and(|state| *state.name() == "minecraft:bell")
            {
                return false;
            }
            let mobs = groups
                .iter()
                .filter(|(key, _)| (key.x - (x >> 4)).abs() <= 3 && (key.z - (z >> 4)).abs() <= 3)
                .flat_map(|(_, group)| group.iter());
            let audience = ring.audience.get_or_insert_with(|| {
                mobs.clone()
                    .filter(|mob| {
                        mob.health > 0.
                            && mob
                                .pose
                                .pos
                                .into_iter()
                                .zip(center(ring.pos))
                                .all(|(axis, bell)| (axis - bell).abs() <= 48.5)
                    })
                    .map(|mob| mob.id)
                    .collect()
            });
            let nearby = || {
                mobs.clone()
                    .filter(|mob| mob.health > 0. && audience.contains(&mob.id))
            };
            if (RESONANCE_DELAY..50).contains(&age)
                && ring.started.is_none()
                && nearby().any(|mob| raider_within(mob, ring.pos, HEAR_RADIUS))
            {
                ring.started = Some(now);
                sim.play_sound(
                    "minecraft:block.bell.resonate",
                    crate::protocol::sound::BLOCKS,
                    center(ring.pos),
                    1.,
                    1.,
                );
            }
            if ring
                .started
                .is_some_and(|started| now.saturating_sub(started) >= RESONANCE_LENGTH)
            {
                for mob in nearby().filter(|mob| raider_within(mob, ring.pos, REVEAL_RADIUS)) {
                    revealed.insert(mob.id);
                }
                // The Java client renders the colored resonance particles
                // from the bell ring block event already sent to watchers.
                return false;
            }
            age < 50 || ring.started.is_some()
        });
    }
    revealed
}

fn raider_within(mob: &Mob, pos: Pos, radius: f64) -> bool {
    mob.health > 0. && mob.kind.raider() && distance(mob.pose.pos, pos) < radius * radius
}

pub(in crate::play::world::mobs) fn apply_glow(mob: &mut Mob) -> io::Result<()> {
    mob.effects.give(
        crate::effects::Kind::Glowing,
        crate::effects::Details {
            duration: 60,
            amplifier: 0,
            ambient: false,
            visible: true,
            icon: true,
        },
    )?;
    Ok(())
}

fn proper(state: &crate::registry::BlockState, face: usize, y: f64) -> bool {
    if !(2..6).contains(&face) || y > f64::from(0.8124f32) {
        return false;
    }
    let parallel = crate::redstone::direction(state) / 2 == face / 2;
    match state
        .pairs()
        .find(|&(key, _)| key == "attachment")
        .map(|(_, v)| v)
    {
        Some("floor") => parallel,
        Some("single_wall" | "double_wall") => !parallel,
        Some("ceiling") => true,
        _ => false,
    }
}

impl World {
    pub(in crate::play) fn use_bell(
        &self,
        view: &View,
        slot: &roster::Slot,
        pos: Pos,
        face: usize,
        height: f64,
    ) -> io::Result<bool> {
        let center = view.center;
        let (id, uuid) = (slot.id, slot.profile_id);
        let mobs = self.mobs.clone();
        self.call(center, move |chunks| {
            let Some(sim) = mobs.get() else { return false };
            let Some(owner) = sim.owner.upgrade() else {
                return false;
            };
            if sim.players.shot_player(id, &owner) != Some(uuid)
                || sim.players.block_user(id, Some(center), pos, 1.).is_none()
            {
                return false;
            }
            sim.ring_bell(chunks, pos, face, Some(height), Some((id, uuid)))
        })
    }
}

impl Simulation {
    /// True means the block consumed the click even when BellRingEvent vetoed
    /// the effects. Redstone omits the hit test and supplies the facing.
    pub(in crate::play::world) fn ring_bell(
        &self,
        chunks: &mut Chunks,
        pos: Pos,
        face: usize,
        height: Option<f64>,
        player: Option<(i32, [u8; 16])>,
    ) -> bool {
        self.ring_from(chunks, pos, face, height, player, None)
    }

    pub(super) fn ring_from(
        &self,
        chunks: &mut Chunks,
        pos @ [x, y, z]: Pos,
        face: usize,
        height: Option<f64>,
        player: Option<(i32, [u8; 16])>,
        villager: Option<(i32, crate::play::HitMob)>,
    ) -> bool {
        let Some(owner) = self.owner.upgrade() else {
            return false;
        };
        let Some(loaded) = chunks
            .get_mut(&key(pos))
            .filter(|c| self.gameplay_editable(c) && owner.owns(key(pos)))
        else {
            return false;
        };
        let chunk = loaded.chunk.read().unwrap().clone();
        let Some(state) = chunk
            .block(x, y, z)
            .and_then(|s| self.registry.block_id(s))
            .and_then(|id| self.registry.block_state(id))
            .filter(|s| s.name == "minecraft:bell")
        else {
            return false;
        };
        let face = if villager.is_some() {
            crate::redstone::direction(state)
        } else {
            face
        };
        if height.is_some_and(|h| !proper(state, face, h)) {
            return false;
        }
        if let Some(callback) = &self.bell_events
            && !callback(BellEvent {
                pos,
                face,
                player,
                villager: villager.clone(),
                chunk,
                owner,
            })
        {
            return true;
        }
        loaded.effects.bell(&self.registry, pos, face);
        if let Some((id, uuid)) = player {
            self.players
                .credit_statistic(id, uuid, "minecraft:custom", "minecraft:bell_ring", 1);
        }
        // Never mutate the published mob groups inside a circuit callback.
        // Multiple rings at one position during this tick refresh one memory.
        let now = self.clock.game_time();
        let rings = &mut loaded.village_sites.rings;
        rings.retain(|&(_, t)| t == now);
        if !rings.iter().any(|&(p, _)| p == pos) {
            rings.push((pos, now));
        }
        let resonances = &mut loaded.village_sites.resonances;
        resonances.retain(|ring| ring.pos != pos);
        resonances.push(Resonance {
            pos,
            tick: now,
            audience: None,
            started: None,
        });
        chunks.terrain.lock().unwrap().sites.insert(key(pos));
        if let Some(holder) = self.circuit.upgrade()
            && let Some(power) = holder.get()
        {
            let actor = player
                .map(|(id, _)| crate::play::PlateEntity::Player(id))
                .or_else(|| villager.map(|(id, m)| crate::play::PlateEntity::Mob(id, m)));
            power.contact_event(chunks, self, pos, "minecraft:block_change", actor.as_ref());
        }
        true
    }
}

// LocateHidingPlace prefers a nearby bed, then any HOME in range (even
// claimed), falling back to the villager's own remembered home.
pub(super) fn hiding_place(chunks: &Chunks, mob: &mut Mob, radius: i32, close: f64) -> Option<Pos> {
    let origin @ [x, _, z] = mob.pose.pos.map(|p| p.floor() as i32);
    let mut homes = Vec::new();
    for cx in (x - radius) >> 4..=(x + radius) >> 4 {
        for cz in (z - radius) >> 4..=(z + radius) >> 4 {
            let Some(loaded) = chunks.get(&ChunkPos::new(cx, cz)) else {
                continue;
            };
            for site in &loaded.village_sites.points {
                if site.kind.id != HOME {
                    continue;
                }
                if distance(mob.pose.pos, site.pos) < close * close {
                    return Some(site.pos);
                }
                if distance(center(origin), site.pos) <= f64::from(radius * radius) {
                    homes.push(site.pos)
                }
            }
        }
    }
    if homes.is_empty() {
        return mob.villager.home;
    }
    let mut rng = mob.brain.rng();
    let index = rng.next_bounded(homes.len() as i32) as usize;
    mob.brain.random = rng.state().seed;
    Some(homes[index])
}

impl Village {
    // None resumes the normal daily schedule. Some(None) is a villager
    // already sheltered, waiting to wake or without a destination.
    pub(super) fn react_to_bell(
        &self,
        chunks: &Chunks,
        mob: &mut Mob,
    ) -> Option<Option<(Point, Point)>> {
        let ai = &mut mob.villager.ai;
        if let Some(heard) = self
            .rings
            .iter()
            .filter(|(p, _)| distance(mob.pose.pos, *p) < 32. * 32.)
            .map(|&(_, t)| t)
            .max()
        {
            if !ai.hiding(self.now) {
                let plan = ai.plan();
                plan.hiding_place = None;
                plan.next_hide_search = self.now;
                mob.brain.target = None;
                mob.brain.path.clear();
                mob.brain.look_target = None;
            }
            ai.bell = Some(heard);
        }
        if !ai.hiding(self.now) {
            if ai.bell.take().is_some() {
                ai.speed = 0.;
                ai.plan().next_activity = self.now;
                ai.plan().hiding_place = None;
            }
            return None;
        }
        if ai.sleeping.is_some() || mob.brain.panic > 0 || mob.villager.trades.customer().is_some()
        {
            ai.speed = 0.;
            return Some(None);
        }
        ai.speed = 0.625;
        let plan = ai.plan();
        if plan.hiding_place.is_none() && self.now >= plan.next_hide_search {
            plan.next_hide_search = self.now + 20;
            let place = hiding_place(chunks, mob, 32, 2.);
            mob.villager.ai.plan().hiding_place = place;
        }
        let destination = mob.villager.ai.plan().hiding_place;
        if destination.is_none() {
            mob.brain.cooldown = 20
        }
        Some(destination.and_then(|p| activity::approach(mob, p, 2.)))
    }
}

#[test]
fn bell_reveal_checks_living_raiders_and_applies_temporary_glow() -> io::Result<()> {
    use crate::effects::Kind::Glowing;
    let bell = [0; 3];
    let mut pillager = Mob::new(1, Kind::Pillager, Default::default(), false)?;
    let villager = Mob::new(2, Kind::Villager, Default::default(), false)?;
    pillager.pose.pos = [40.5, 0.5, 0.5];
    assert!(!raider_within(&pillager, bell, HEAR_RADIUS));
    assert!(raider_within(&pillager, bell, REVEAL_RADIUS));
    assert!(!raider_within(&villager, bell, REVEAL_RADIUS));
    apply_glow(&mut pillager)?;
    assert_eq!(
        pillager.effects.get(Glowing).unwrap().current().duration,
        60
    );
    for tick in 0..60 {
        pillager.effects.tick(tick);
    }
    assert!(pillager.effects.get(Glowing).is_none());
    pillager.health = 0.;
    assert!(!raider_within(&pillager, bell, REVEAL_RADIUS));
    Ok(())
}
