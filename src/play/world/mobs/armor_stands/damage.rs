//! ArmorStand.hurtServer bypasses normal living damage, invulnerability
//! frames and armor absorption. In particular, lava ignites the stand but
//! only its subsequent on_fire ticks can consume health.
use super::use_stand::{Actor, Change};
use super::*;
use crate::drops::GroundItem;
use crate::drops::motion::Blocks;
use crate::play::world::farming::blast::BlastSource;
use crate::random::RandomSource;

#[derive(Default)]
pub(super) struct Contact {
    fire: Option<([i32; 3], f32)>,
    campfire: Option<([i32; 3], f32)>,
    lava: Option<[i32; 3]>,
    pub(super) immersed: bool,
    wet: bool,
}

impl Contact {
    /// Entity.checkInsideBlocks follows the clipped axes in movement
    /// order. A diagonal can pass *around* the corner of a fire cell.
    pub(super) fn swept(
        sim: &Simulation,
        chunks: &Chunks,
        mut body: CollisionBox,
        moved: [f64; 3],
    ) -> io::Result<Self> {
        let mut contact = Self::default();
        let axes = if moved[0].abs() < moved[2].abs() {
            [1, 2, 0]
        } else {
            [1, 0, 2]
        };
        for axis in axes {
            if moved[axis] == 0. {
                continue;
            }
            let mut delta = [0.; 3];
            delta[axis] = moved[axis];
            let part = Self::sample(sim, chunks, body.swept(delta))?;
            contact.fire = part.fire.or(contact.fire);
            contact.campfire = part.campfire.or(contact.campfire);
            contact.lava = part.lava.or(contact.lava);
            contact.immersed |= part.immersed;
            contact.wet |= part.wet;
            body = body.translated(delta);
        }
        Ok(contact)
    }

    pub(super) fn sample(
        sim: &Simulation,
        chunks: &Chunks,
        body: CollisionBox,
    ) -> io::Result<Self> {
        let mut blocks = Blocks {
            registry: &sim.registry,
            block: |x: i32, y: i32, z: i32| {
                let loaded = chunks.get(&ChunkPos::new(x >> 4, z >> 4))?;
                let chunk = loaded.chunk.read().unwrap();
                sim.registry.block_id(chunk.block(x, y, z)?)
            },
        };
        let mut touch = Self::default();
        let inset = f64::from(1.0e-5f32);
        let [x0, y0, z0] = body.min.map(|v| (v + inset).floor() as i32);
        let [x1, y1, z1] = body.max.map(|v| (v - inset).floor() as i32);
        for z in z0..=z1 {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let pos = [x, y, z];
                    let Some((state, meta)) = blocks.at(pos)? else {
                        continue;
                    };
                    let name = state.name.as_str();
                    match name {
                        "minecraft:fire" | "minecraft:soul_fire" => {
                            touch.fire =
                                Some((pos, if name == "minecraft:fire" { 1. } else { 2. }));
                        }
                        "minecraft:campfire" | "minecraft:soul_campfire"
                            if state.pairs().any(|p| p == ("lit", "true")) =>
                        {
                            touch.campfire =
                                Some((pos, if name == "minecraft:campfire" { 1. } else { 2. }));
                        }
                        "minecraft:powder_snow" => touch.wet = true,
                        "minecraft:lava_cauldron" => {
                            if let Some(id) = (blocks.block)(x, y, z)
                                && crate::fluids::containers::cauldron_contact(
                                    &sim.registry,
                                    id,
                                    pos,
                                    body,
                                )
                                .is_some()
                            {
                                touch.lava = Some(pos);
                            }
                        }
                        _ => {}
                    }
                    let Some((kind, height)) = sim.registry.fluid_properties(meta)? else {
                        continue;
                    };
                    let full = blocks
                        .fluid([x, y + 1, z])?
                        .is_some_and(|(above, _)| kind == above);
                    let top = f64::from(y) + if full { 1. } else { f64::from(height) };
                    if top > body.min[1] + inset {
                        if kind == "lava" {
                            touch.lava = Some(pos);
                            touch.immersed = true;
                        } else {
                            touch.wet = true;
                        }
                    }
                }
            }
        }
        Ok(touch)
    }
}

impl ArmorStand {
    fn ignite(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        actor: &Actor<'_>,
        mut seconds: f32,
        block: bool,
    ) -> bool {
        if !self.event(chunks, sim, actor, Change::Ignite(&mut seconds, block))
            || !seconds.is_finite()
            || seconds < 0.
        {
            return false;
        }
        self.fire_ticks = self.fire_ticks.max((seconds * 20.).floor() as i16);
        true
    }

    /// Return true only when the death was accepted. The caller publishes
    /// the staged drops in the same checkpoint as removal of this stand.
    pub(super) fn hurt_by(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
        cause: StandCause<'_>,
        amount: f32,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<bool> {
        if (self.appearance.marker() || self.invulnerable) && !matches!(cause, StandCause::Void) {
            return Ok(false);
        }
        let actor = Actor::environment(cause);
        if !self.event(chunks, sim, &actor, Change::Damage(amount)) {
            return Ok(false);
        }
        let cost = match cause {
            StandCause::Void => {
                return Ok(self.event(chunks, sim, &actor, Change::Death(amount, &[])));
            }
            StandCause::Lava(_) => return Ok(false),
            StandCause::Fire(_) | StandCause::Campfire(_) if self.fire_ticks <= 0 => {
                self.ignite(sim, chunks, &actor, 5., false);
                return Ok(false);
            }
            StandCause::Fire(_) | StandCause::Campfire(_) => 0.15,
            StandCause::Burning => 4.,
            _ => self.health,
        };
        if self.health - cost > 0.5 {
            self.health -= cost;
            return Ok(false);
        }

        if !self.silent {
            sim.play_sound(
                "minecraft:entity.armor_stand.break",
                6,
                self.pose.pos,
                1.,
                1.,
            );
        }
        let items = self.equipment_drops();
        if !self.event(chunks, sim, &actor, Change::Death(amount, &items)) {
            return Ok(false);
        }
        if sim.clock.rules().block_drops && !items.is_empty() {
            let mut above = self.pose.pos.map(|v| v.floor() as i32);
            above[1] += 1;
            drops.extend(ground.prepare(chunks, ground::Source::Block(above), items)?);
        }
        if sim
            .reload
            .get(sim.vanilla_fixes.mc132878, |s| s.vanilla_fixes.mc132878)
        {
            self.breaking(sim);
        }
        Ok(true)
    }

    pub(super) fn contact(
        &mut self,
        sim: &Simulation,
        chunks: &Chunks,
        ground: &ground::Ground,
        contact: &Contact,
        drops: &mut Vec<GroundItem>,
    ) -> io::Result<bool> {
        // Campfire damage runs inline; deferred fire/lava ignition is
        // followed by the block's damage call, then extinguishing effects.
        let was_burning = self.fire_ticks > 0;
        if let Some((pos, amount)) = contact.campfire
            && self.hurt_by(
                sim,
                chunks,
                ground,
                StandCause::Campfire(pos),
                amount,
                drops,
            )?
        {
            return Ok(true);
        }
        if let Some((pos, amount)) = contact.fire {
            let cause = StandCause::Fire(pos);
            if self.fire_ticks < 0 {
                self.fire_ticks += 1;
            }
            if self.fire_ticks >= 0
                && !self.ignite(sim, chunks, &Actor::environment(cause), 8., true)
            {
                self.fire_ticks -= 1;
            }
            if self.hurt_by(sim, chunks, ground, cause, amount, drops)? {
                return Ok(true);
            }
        }
        if let Some(pos) = contact.lava {
            let cause = StandCause::Lava(pos);
            if self.fire_ticks > 0 {
                self.fire_ticks = self.fire_ticks.max(300);
            } else {
                self.ignite(sim, chunks, &Actor::environment(cause), 15., true);
            }
            self.hurt_by(sim, chunks, ground, cause, 4., drops)?;
        }
        if self.fire_ticks > 0 && (contact.wet || self.in_rain(sim, chunks)) {
            self.fire_ticks = 0;
            if was_burning && !self.silent {
                let pitch = {
                    let mut random = sim.sound_seed.lock().unwrap();
                    1.6 + (random.next_float() - random.next_float()) * 0.4
                };
                sim.play_sound(
                    "minecraft:entity.generic.extinguish_fire",
                    6,
                    self.pose.pos,
                    0.7,
                    pitch,
                );
            }
        }
        self.fire_ticks = self.fire_ticks.max(0);
        Ok(false)
    }

    fn in_rain(&self, sim: &Simulation, chunks: &Chunks) -> bool {
        if !sim.is_raining() {
            return false;
        }
        let key = self.pose.chunk();
        let mut terrain = HashMap::new();
        for at in grid(key).filter(|p| p.x.abs_diff(key.x) <= 1 && p.z.abs_diff(key.z) <= 1) {
            if let Some(loaded) = chunks.get(&at) {
                terrain.insert(at, loaded.chunk.read().unwrap().clone());
            }
        }
        let feet = self.pose.pos.map(|v| v.floor() as i32);
        let head = [feet[0], self.body().max[1].floor() as i32, feet[2]];
        sim.raining_at(&terrain, feet) || sim.raining_at(&terrain, head)
    }
}

#[derive(Default)]
pub(in crate::play::world::mobs) struct Shattered {
    losses: Vec<(ChunkPos, i32, [u8; 16], Vec<GroundItem>)>,
}

impl Simulation {
    pub(in crate::play::world::mobs) fn blast_stands(
        &self,
        chunks: &Chunks,
        ground: &ground::Ground,
        gust: &Gust<'_>,
        blast: BlastSource,
    ) -> io::Result<Shattered> {
        let mut result = Shattered::default();
        let center = gust.center.map(|v| v.floor() as i32);
        let cause = match blast {
            BlastSource::Creeper {
                entity,
                uuid,
                pose,
                health,
                powered,
                radius,
                ..
            } => {
                if !self.clock.rules().mob_griefing {
                    return Ok(result);
                }
                StandCause::Creeper(crate::play::CreeperSource {
                    id: entity,
                    uuid,
                    pose,
                    health,
                    powered,
                    radius,
                })
            }
            BlastSource::Block { prior, .. } => StandCause::RespawnBlock(center, prior),
            BlastSource::Crystal {
                entity,
                uuid,
                showing_base,
                attacker,
                ..
            } => StandCause::Crystal {
                entity,
                uuid,
                center: gust.center,
                base: showing_base,
                attacker,
            },
            BlastSource::Pillar
            | BlastSource::Plugin { .. }
            | BlastSource::Tnt { .. }
            | BlastSource::Fireball { .. } => StandCause::Explosion,
        };
        let candidates = {
            let all = self.stands.lock().unwrap();
            if all.is_empty() {
                return Ok(result);
            }
            let columns = if gust.radius > farming::blast::MAX_RADIUS {
                gust.loaded_columns()
            } else {
                grid(ChunkPos::new(center[0] >> 4, center[2] >> 4)).collect()
            };
            columns
                .into_iter()
                .filter(|key| gust.loaded(*key))
                .filter_map(|key| all.get(&key))
                .flatten()
                .cloned()
                .collect::<Vec<_>>()
        };
        for mut stand in candidates {
            if stand.appearance.invisible || stand.appearance.marker() {
                continue;
            }
            let mut eye = stand.pose.pos;
            eye[1] += f64::from(if stand.appearance.small() {
                0.9875f32
            } else {
                1.7775f32
            });
            if let Some((damage, _)) = gust.impact(stand.pose.pos, eye, stand.body(), 1.) {
                let mut drops = Vec::new();
                if stand.hurt_by(self, chunks, ground, cause, damage, &mut drops)? {
                    result
                        .losses
                        .push((stand.pose.chunk(), stand.id, stand.uuid, drops));
                }
            }
        }
        Ok(result)
    }

    /// Called with the blast's rewards guard, after the existing ground
    /// population has been affected. Fresh equipment survives this blast.
    pub(in crate::play::world::mobs) fn publish_shattered(
        &self,
        ground: &ground::Ground,
        shattered: Shattered,
    ) {
        if shattered.losses.is_empty() {
            return;
        }
        let mut items = Vec::new();
        let mut all = self.stands.lock().unwrap();
        for (key, id, uuid, drops) in shattered.losses {
            if let Some(group) = all.get_mut(&key)
                && let Some(index) = group.iter().position(|s| s.id == id && s.uuid == uuid)
            {
                group.remove(index);
                if group.is_empty() {
                    all.remove(&key);
                }
                items.extend(drops);
            }
        }
        drop(all);
        if !items.is_empty() {
            ground.publish(items);
        }
    }
}

impl Simulation {
    pub(in crate::play::world::mobs) fn command_stand(
        &self,
        chunks: &Chunks,
        ground: Option<&ground::Ground>,
        key: ChunkPos,
        target: crate::commands::data::Candidate,
        hit: &crate::play::game::command::mailbox::harm::Hit,
    ) -> io::Result<Option<bool>> {
        let Some(ground) = ground else {
            return Ok(None);
        };
        let Some(mut stand) = self.stands.lock().unwrap().get(&key).and_then(|group| {
            group
                .iter()
                .find(|s| s.id == target.id && s.uuid == target.uuid)
                .cloned()
        }) else {
            return Ok(None);
        };
        if !self.clock.rules().mob_griefing
            && hit
                .cause
                .as_ref()
                .is_some_and(|a| Kind::from_id(a.actor.kind).is_some())
        {
            return Ok(Some(false));
        }
        let mut drops = Vec::new();
        let pos = stand.pose.pos.map(|x| x.floor() as i32);
        let cause = match hit.kind {
            _ if crate::armor::tags::DamageTags::new(&self.registry, hit.kind)
                .has("minecraft:bypasses_invulnerability") =>
            {
                Some(StandCause::Void)
            }
            _ if crate::armor::tags::DamageTags::new(&self.registry, hit.kind)
                .has("minecraft:is_explosion") =>
            {
                Some(StandCause::Explosion)
            }
            "minecraft:in_fire" => Some(StandCause::Fire(pos)),
            "minecraft:campfire" => Some(StandCause::Campfire(pos)),
            "minecraft:on_fire" => Some(StandCause::Burning),
            _ => None,
        };
        let (remove, result) = if let Some(cause) = cause {
            // These branches can remove the stand while hurtServer returns false.
            (
                stand.hurt_by(self, chunks, ground, cause, hit.amount, &mut drops)?,
                false,
            )
        } else {
            if stand.invulnerable || stand.appearance.marker() {
                return Ok(Some(false));
            }
            let actor = Actor::environment(StandCause::Player);
            if !stand.event(chunks, self, &actor, Change::Damage(hit.amount)) {
                return Ok(Some(false));
            }
            let always = crate::armor::tags::DamageTags::new(&self.registry, hit.kind)
                .has("minecraft:always_kills_armor_stands");
            if !always
                && !crate::armor::tags::DamageTags::new(&self.registry, hit.kind)
                    .has("minecraft:is_player_attack")
            {
                return Ok(Some(false));
            }
            let now = self.clock.game_time();
            if !always && now.wrapping_sub(stand.last_hit) > 5 {
                stand.last_hit = now;
                stand.wobble = stand.wobble.wrapping_add(1);
                (false, true)
            } else {
                let mut items = vec![stand.stack()?];
                items.extend(stand.equipment_drops());
                let remove = stand.event(chunks, self, &actor, Change::Death(hit.amount, &items));
                if remove && self.clock.rules().block_drops {
                    for (i, item) in items.into_iter().enumerate() {
                        let mut cell = pos;
                        if i > 0 {
                            cell[1] += 1;
                        }
                        drops.extend(ground.prepare(
                            chunks,
                            ground::Source::Block(cell),
                            vec![item],
                        )?);
                    }
                }
                stand.breaking(self);
                (remove, true)
            }
        };
        let _guard = self.rewards.read().unwrap();
        let mut actors = self.stands.lock().unwrap();
        let Some(group) = actors.get_mut(&key) else {
            return Ok(None);
        };
        let Some(index) = group
            .iter()
            .position(|s| s.id == stand.id && s.uuid == stand.uuid)
        else {
            return Ok(None);
        };
        if remove {
            group.remove(index);
        } else {
            group[index] = stand;
        }
        drop(actors);
        ground.publish(drops);
        Ok(Some(result))
    }
}
