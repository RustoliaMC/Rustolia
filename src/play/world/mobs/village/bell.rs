//! BellBlock.onHit and the owner-local HEARD_BELL_TIME / HIDE behavior.
//! The ring is a transient block event. No brain or bell NBT is written.
use super::*;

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
