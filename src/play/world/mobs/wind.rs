//! ServerExplosion exposure for wind, respawn blocks and End crystals.
//! Wind only pushes. The other explosions also deal damage.
use super::*;
use crate::drops::motion::{MAX_COMPONENT, push};
use crate::play::world::farming::blast::{BlastSource, MAX_RADIUS};
use crate::random::RandomSource;
use crate::registry::CollisionBox;

mod charge;
#[cfg(test)]
mod owner;

pub(super) struct Burst {
    center: Point,
    radius: f32,
    // None denotes the Wind Charged status effect.
    breeze: Option<bool>,
}

type Point = [f64; 3];
type Pos = [i32; 3];

fn cell([x, _, z]: Pos) -> ChunkPos {
    ChunkPos::new(x >> 4, z >> 4)
}

fn length([x, y, z]: Point) -> f64 {
    (x * x + y * y + z * z).sqrt()
}

pub(in crate::play) struct Gust<'a> {
    pub center: Point,
    pub radius: f32,
    pub count: usize,
    pub registry: &'a RegistrySnapshot,
    pub excluded: Option<(i32, [u8; 16])>,
    pub legacy_blast: bool,
    pub disable_player_knockback: bool,
    exposure_cache: Option<Mutex<HashMap<[u64; 6], Option<f32>>>>,
    terrain: HashMap<ChunkPos, Arc<ChunkData>>,
}

impl Gust<'_> {
    pub fn affects(&self, id: i32, uuid: [u8; 16]) -> bool {
        self.excluded != Some((id, uuid))
    }

    pub fn loaded(&self, key: ChunkPos) -> bool {
        self.terrain.contains_key(&key)
    }

    pub(in crate::play::world) fn loaded_columns(&self) -> Vec<ChunkPos> {
        let mut columns: Vec<_> = self.terrain.keys().copied().collect();
        columns.sort_unstable_by_key(|key| (key.z, key.x));
        columns
    }

    fn read(&self, pos @ [x, y, z]: Pos) -> Option<u32> {
        let chunk = self.terrain.get(&cell(pos))?;
        if !(-64..320).contains(&y) {
            return self.registry.default_block_state("minecraft:air");
        }
        self.registry.block_id(chunk.block(x, y, z)?)
    }

    // Moonrise's getSeenFraction accumulates each axis in double precision.
    // Missing terrain cannot authorize an impulse through an unloaded wall.
    fn exposure(&self, body: CollisionBox) -> Option<f32> {
        let Some(cache) = &self.exposure_cache else {
            return self.sample_exposure(body);
        };
        let key =
            std::array::from_fn(|i| if i < 3 { body.min[i] } else { body.max[i - 3] }.to_bits());
        *cache
            .lock()
            .unwrap()
            .entry(key)
            .or_insert_with(|| self.sample_exposure(body))
    }

    fn sample_exposure(&self, body: CollisionBox) -> Option<f32> {
        let span: Point = std::array::from_fn(|i| body.max[i] - body.min[i]);
        if !span.into_iter().all(|d| d.is_finite() && d >= 0.) {
            return None;
        }
        // Preserve the vanilla sample spacing for normal bodies and bound
        // the number of samples for oversized entities.
        let step = span.map(|d| 1. / (d.min(64.) * 2. + 1.));
        let mut offset = body.min;
        for i in [0, 2] {
            offset[i] += (1. - (1. / step[i]).floor() * step[i]) * 0.5;
        }
        let mut total = 0;
        let mut visible = 0;
        let mut t = [0.0f64; 3];
        while t[0] <= 1. {
            t[1] = 0.;
            while t[1] <= 1. {
                t[2] = 0.;
                while t[2] <= 1. {
                    let from = std::array::from_fn(|i| t[i].mul_add(span[i], offset[i]));
                    if crate::targeting::clear_path(self.registry, from, self.center, |p| {
                        self.read(p)
                    })? {
                        visible += 1;
                    }
                    total += 1;
                    t[2] += step[2];
                }
                t[1] += step[1];
            }
            t[0] += step[0];
        }
        Some(visible as f32 / total as f32)
    }

    #[cfg(test)]
    pub fn impulse(&self, pos: Point, eye: Point, body: CollisionBox) -> Option<Point> {
        self.scaled_impulse(pos, eye, body, 1.)
    }

    pub fn scaled_impulse(
        &self,
        pos: Point,
        eye: Point,
        body: CollisionBox,
        factor: f64,
    ) -> Option<Point> {
        self.impact(pos, eye, body, factor)
            .map(|(_, impulse)| impulse)
    }

    /// ExplosionDamageCalculator.getEntityDamageAmount uses the unclipped
    /// exposure factor. Blast protection scales the impulse independently.
    pub(in crate::play) fn impact(
        &self,
        pos: Point,
        eye: Point,
        body: CollisionBox,
        factor: f64,
    ) -> Option<(f32, Point)> {
        let (power, diameter) = self.blast_exposure(pos, body)?;
        Some((
            blast_damage(power, diameter),
            blast_impulse(self.direction(eye), power, factor),
        ))
    }

    fn direction(&self, point: Point) -> Point {
        std::array::from_fn(|i| point[i] - self.center[i])
    }

    fn blast_exposure(&self, pos: Point, body: CollisionBox) -> Option<(f64, f64)> {
        if !self.radius.is_finite() || self.radius < 1e-5 {
            return None;
        }
        // Eligibility is measured at the feet. Only direction uses the eyes.
        let diameter = 2. * f64::from(self.radius);
        let distance = length(self.direction(pos)) / diameter;
        if !(0.0..=1.).contains(&distance) || !self.loaded(cell(pos.map(|v| v.floor() as i32))) {
            return None;
        }
        let power = (1. - distance) * f64::from(self.exposure(body)?);
        Some((power, diameter))
    }

    fn mob_blast_impulse(&self, mob: &Mob, power: f64) -> Point {
        let factor = if self.legacy_blast {
            mob.legacy_explosion_multiplier()
        } else {
            mob.explosion_multiplier()
        };
        blast_impulse(self.direction(mob.eyes()), power, factor)
    }

    fn dragon_damage(&self, dragon: &crate::play::world::Dragon) -> Option<[Option<f32>; 8]> {
        let diameter = 2. * f64::from(self.radius);
        let distance = |point: Point| length(std::array::from_fn(|i| point[i] - self.center[i]));
        if distance(dragon.pose.pos) > diameter {
            return None;
        }
        let extent = diameter + 1.;
        let search = CollisionBox {
            min: self.center.map(|p| (p - extent).floor()),
            max: self.center.map(|p| (p + extent).floor()),
        };
        // ServerExplosion samples the parent once, then uses each part's
        // distance and membership in the original entity query.
        let exposure = f64::from(self.exposure(dragon.body_box())?);
        Some(std::array::from_fn(|i| {
            search.intersects_entity(&dragon.part_box(i)).then(|| {
                let power = (1. - distance(dragon.parts[i]) / diameter) * exposure;
                blast_damage(power, diameter)
            })
        }))
    }
}

fn blast_damage(power: f64, diameter: f64) -> f32 {
    ((power * power + power) / 2. * 7. * diameter + 1.) as f32
}

fn blast_impulse(direction: Point, power: f64, factor: f64) -> Point {
    let norm = length(direction);
    if !norm.is_finite() || norm < f64::from(1e-5f32) || !factor.is_finite() {
        return [0.; 3];
    }
    let strength = (power * factor).clamp(-MAX_COMPONENT, MAX_COMPONENT);
    direction.map(|d| d / norm * strength)
}

#[test]
fn stacked_blast_impulses_are_bounded_at_coincident_and_nearby_positions() {
    for (direction, expected) in [
        ([0.; 3], [0.; 3]),
        ([f64::from_bits(1), 0., 0.], [0.; 3]),
        ([1e-4, 0., 0.], [MAX_COMPONENT, 0., 0.]),
        ([0., 0.595, 0.], [0., MAX_COMPONENT, 0.]),
    ] {
        let mut motion = [0.; 3];
        for _ in 0..50 {
            push(&mut motion, blast_impulse(direction, 1., 1.));
        }
        assert_eq!(motion, expected);
    }
    assert_eq!(blast_impulse([f64::INFINITY, 0., 0.], 1., 1.), [0.; 3]);
    assert_eq!(blast_impulse([1., 0., 0.], 1., f64::NAN), [0.; 3]);
}

// SimpleExplosionDamageCalculator treats only BLOCKS_WIND_CHARGE_EXPLOSIONS
// (bedrock and barrier) as resistant. Paper excludes additional permanent
// blocks from the result without making them ray blockers.
#[derive(Clone, Copy)]
enum Cell {
    Stop,
    Pass,
    Hit,
}

fn classify(name: &str) -> Cell {
    match name {
        "minecraft:bedrock" | "minecraft:barrier" => Cell::Stop,
        "minecraft:air"
        | "minecraft:cave_air"
        | "minecraft:void_air"
        | "minecraft:end_portal_frame"
        | "minecraft:end_portal"
        | "minecraft:end_gateway"
        | "minecraft:command_block"
        | "minecraft:repeating_command_block"
        | "minecraft:chain_command_block"
        | "minecraft:structure_block"
        | "minecraft:jigsaw" => Cell::Pass,
        _ => Cell::Hit,
    }
}

pub(in crate::play::world) fn rays() -> &'static [Point] {
    static RAYS: std::sync::OnceLock<Vec<Point>> = std::sync::OnceLock::new();
    RAYS.get_or_init(|| {
        let mut rays = Vec::with_capacity(1352);
        for x in 0..16 {
            for y in 0..16 {
                for z in 0..16 {
                    if [x, y, z].iter().any(|&i| i == 0 || i == 15) {
                        let d = [x, y, z].map(|v| f64::from(v as f32 / 15. * 2. - 1.));
                        let norm = length(d);
                        rays.push(d.map(|v| v / norm * f64::from(0.3f32)));
                    }
                }
            }
        }
        rays
    })
}

fn positions(
    center: Point,
    radius: f32,
    random: &mut impl RandomSource,
    mut read: impl FnMut(Pos) -> Cell,
) -> Vec<Pos> {
    let mut blocks = Vec::new();
    let mut cache = HashMap::new();
    for direction in rays() {
        let mut at = center;
        let mut power = radius * (0.7 + random.next_float() * 0.6);
        while power > 0. {
            let p = at.map(|v| v.floor() as i32);
            let block = cache.entry(p).or_insert_with(|| {
                let block = read(p);
                if matches!(block, Cell::Hit) {
                    blocks.push(p);
                }
                block
            });
            if matches!(block, Cell::Stop) {
                break;
            }
            power -= 0.22500001;
            for i in 0..3 {
                at[i] += direction[i];
            }
        }
    }
    // Util.shuffle, then the reversed non-air list used by CraftBukkit.
    for size in (2..=blocks.len()).rev() {
        blocks.swap(size - 1, random.next_bounded(size as i32) as usize);
    }
    blocks.reverse();
    blocks
}

impl Simulation {
    pub(in crate::play::world) fn damaging_blast(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        center: Point,
        blast: BlastSource,
        count: usize,
    ) -> io::Result<()> {
        self.resolve_blast(chunks, live, ground, None, center, blast, count)
            .map(|_| ())
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::play::world) fn resolve_blast(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        center: Point,
        blast: BlastSource,
        count: usize,
    ) -> io::Result<Gust<'_>> {
        // Sample after removal so the former anchor does not block rays.
        // A mobile source may be at the owner's edge. Never query a missing
        // or foreign column, or let missing terrain confer clear sight.
        let key = cell(center.map(|v| v.floor() as i32));
        let wide = blast.power() > MAX_RADIUS;
        let diameter = f64::from(blast.power()) * 2.;
        let reach = if wide {
            (diameter / 16.).ceil() as u32
        } else if blast.power() > 8. {
            2
        } else {
            1
        };
        let dragon_runtime = self.dragon.upgrade();
        let dragons = dragon_runtime.as_ref().map_or_else(Vec::new, |runtime| {
            runtime
                .local_bodies(live)
                .into_iter()
                .filter(|dragon| {
                    blast.plugin_source().is_none_or(|source| !source.exclude || (source.id, source.uuid) != (dragon.id, dragon.uuid))
                        && length(std::array::from_fn(|i| dragon.pose.pos[i] - center[i])) <= diameter
                })
                .collect()
        });
        // Wide blasts walk the resident columns. The event radius never
        // determines the size of a coordinate loop or causes a chunk load.
        let terrain = if wide {
            let terrain_reach = reach.saturating_add(1);
            chunks
                .iter()
                .filter(|&(pos, loaded)| {
                    pos.x.abs_diff(key.x) <= terrain_reach
                        && pos.z.abs_diff(key.z) <= terrain_reach
                        && loaded.editable
                        && !loaded.copied
                        && loaded.writing.strong_count() == 0
                        && live.owns_full_columns(std::iter::once(*pos))
                })
                .map(|(&pos, loaded)| (pos, loaded.chunk.read().unwrap().clone()))
                .collect()
        } else {
            // The dragon's parent exposure box extends eight blocks past its center.
            let terrain_reach = reach as i32 + i32::from(!dragons.is_empty());
            let mut terrain = HashMap::new();
            for dz in -terrain_reach..=terrain_reach {
                for dx in -terrain_reach..=terrain_reach {
                    let pos = ChunkPos::new(key.x + dx, key.z + dz);
                    if live.owns(pos)
                        && let Some(loaded) = chunks.get(&pos)
                        && loaded.editable
                        && !loaded.copied
                    {
                        terrain.insert(pos, loaded.chunk.read().unwrap().clone());
                    }
                }
            }
            terrain
        };
        let gust = Gust {
            center,
            radius: blast.power(),
            count,
            excluded: blast.plugin_source().filter(|source| source.exclude).map(|source| (source.id, source.uuid)),
            registry: &self.registry,
            legacy_blast: self.combat_settings().use_legacy_blast_protection,
            disable_player_knockback: self.environment.disable_explosion_knockback,
            exposure_cache: self.environment.optimize_explosions.then(Default::default),
            terrain,
        };
        if !gust.radius.is_finite() || gust.radius < 1e-5 {
            return Ok(gust);
        }
        // DamageSources.explosion distinguishes an attributed blast by
        // both direct and indirect sources. Anchors have a dedicated type.
        let cause = match blast {
            BlastSource::Block { .. } => "minecraft:bad_respawn_point",
            BlastSource::Plugin { source: Some(actor), .. } if actor.causing.is_some() => "minecraft:player_explosion",
            BlastSource::Fireball { shot, .. } if shot.owner > 0 => "minecraft:player_explosion",
            BlastSource::Creeper { .. }
            | BlastSource::Crystal { attacker: 1.., .. }
            | BlastSource::Tnt { owner: Some(_), .. } => "minecraft:player_explosion",
            _ => "minecraft:explosion",
        };
        if let Some(runtime) = dragon_runtime {
            let (attacker, credit) = match blast {
                BlastSource::Tnt { source, owner, .. } => (source.player, owner),
                BlastSource::Fireball { shot, .. } => {
                    (shot.owner, shot.player().then_some(shot.shooter))
                }
                BlastSource::Creeper { entity, .. } => (entity, None),
                _ => (0, None),
            };
            if credit.is_some()
                || crate::armor::tags::DamageTags::new(&self.registry, cause)
                    .has("minecraft:always_hurts_ender_dragons")
            {
                for dragon in dragons {
                    if let Some(damage) = gust.dragon_damage(&dragon) {
                        runtime.blast_hit(live, dragon, damage, attacker, credit);
                    }
                }
            }
        }
        let mut impacts = Vec::new();
        self.area_targets_in(chunks, live, key, reach, |pos, index, source| {
            if !gust.affects(source.id, source.uuid) {
                return;
            }
            let feet = source.pose.pos;
            let Some((power, diameter)) = gust.blast_exposure(feet, source.body(feet)) else {
                return;
            };
            let damage = blast_damage(power, diameter);
            let mut mob = source.clone();
            match blast {
                BlastSource::Plugin {
                    sulfur_cube: Some(entity),
                    ..
                } => {
                    if mob.hurt_crystal(&self.registry, damage, entity, -1) {
                        mob.record_direct(entity, "minecraft:sulfur_cube", gust.center);
                    }
                }
                BlastSource::Plugin { source: Some(actor), .. } => {
                    let causing = actor.causing.map_or(-1, |(id, _)| id);
                    if mob.hurt_crystal(&self.registry, damage, actor.id, causing) {
                        if let Some((id, _, kind, at)) = actor.actor {
                            mob.record_direct(id, kind, at);
                        }
                        if let Some((id, uuid)) = actor.causing
                            && self.players.plugin_player_uuid(id) == Some(uuid)
                        {
                            mob.credit_player_hit(uuid);
                        }
                    }
                }
                BlastSource::Pillar | BlastSource::Plugin { .. } => {
                    mob.hurt_pillar(&self.registry, damage)
                }
                BlastSource::Block { .. } => mob.hurt_anchor(&self.registry, damage),
                BlastSource::Creeper { entity, .. } => {
                    mob.hurt_creeper_blast(&self.registry, damage, entity)
                }
                BlastSource::Fireball { shot, .. } => {
                    if mob.kind == Kind::Wither
                        && (shot.spawn
                            || shot.wither.is_some() && shot.owner > 0
                            || mob.wither_friend_damage(
                                &self.registry,
                                shot.shooter_mob.as_ref().map(|source| source.kind),
                            ))
                    {
                        return;
                    }
                    if mob.hurt_crystal(&self.registry, damage, shot.id, shot.owner) {
                        mob.record_direct(
                            shot.id,
                            if shot.wither.is_some() {
                                "minecraft:wither_skull"
                            } else {
                                "minecraft:fireball"
                            },
                            shot.pose.pos,
                        );
                        if shot.player() {
                            mob.credit_player_hit(shot.shooter);
                        }
                    }
                }
                BlastSource::Tnt { source, owner, .. } => {
                    if mob.hurt_crystal(&self.registry, damage, source.id, source.player) {
                        mob.record_direct(source.id, "minecraft:tnt", source.pose.pos);
                        if let Some(uuid) = owner {
                            mob.credit_player_hit(uuid);
                        }
                    }
                }
                BlastSource::Crystal {
                    entity, attacker, ..
                } => {
                    if mob.hurt_crystal(&self.registry, damage, entity, attacker) {
                        mob.record_direct(entity, "minecraft:end_crystal", gust.center);
                        if let Some(uuid) = self.players.plugin_player_uuid(attacker) {
                            mob.credit_player_hit(uuid);
                        }
                    }
                }
            }
            // Immunity to a weaker, repeated hit is not a damage-event veto.
            if mob.kind != Kind::Shulker {
                mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
                let impulse = gust.mob_blast_impulse(&mob, power);
                push(&mut mob.pose.motion, impulse);
            }
            impacts.push(Impact {
                pos,
                index,
                mob,
                sequence: source.damage_sequence,
            });
        });
        self.push_shots(&gust, 1.);
        self.push_tnt(&gust, 1.);
        let vehicles = self.blast_vehicles(chunks, live, ground, &gust, blast)?;
        self.blast_crystals(&gust, live, blast);
        if !matches!(
            blast,
            BlastSource::Creeper { .. }
                | BlastSource::Tnt { .. }
                | BlastSource::Fireball { .. }
                | BlastSource::Plugin { .. }
        ) {
            self.players.damaging_blast(&gust, live, blast);
        }
        let shattered = self.blast_stands(chunks, ground, &gust, blast)?;
        let decorations = self.blast_decorations(chunks, live, ground, &gust, blast)?;
        // Use the preexisting ground population, never the drops created by
        // this blast. Keep damage and death rewards in one checkpoint.
        let _publication = self.rewards.read().unwrap();
        let mut skulls = creeper_blast::SkullDrop::new(
            matches!(blast, BlastSource::Creeper { powered: true, .. })
                && self.clock.rules().mob_drops,
        );
        if blast.keeps_blocks() {
            // KEEP protects ItemEntity but not ExperienceOrb.
            ground.blast(&gust, chunks, live, false, cause);
        } else {
            ground.blast(&gust, chunks, live, true, cause);
        }
        let feedback = vehicles
            .into_iter()
            .filter_map(|vehicle| vehicle.publish(self, chunks, ground, &mut impacts))
            .collect::<Vec<_>>();
        self.publish_shattered(ground, shattered);
        decorations.publish(self, chunks, ground);
        let mut roses = Vec::new();
        let mut skull = None;
        self.publish_area_deaths(chunks, ground, impacts, |victim| {
            if let Some(item) = skulls.take(victim.kind) {
                skull = Some((victim.pose.pos, item));
            }
            if blast.wither() {
                roses.push(victim.clone());
            }
        })?;
        if let Some((pos, item)) = skull {
            let drops = ground.prepare(
                chunks,
                ground::Source::Mob(pos),
                vec![crate::player_data::Item::new(item, 1)?],
            )?;
            ground.publish(drops);
        }
        drop(_publication);
        for victim in &roses {
            self.wither_rose(chunks, live, ground, flow, victim)?;
        }
        for event in feedback {
            event.send(self, chunks);
        }
        Ok(gust)
    }

    pub(super) fn wind_charged(
        &self,
        mob: &Mob,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
    ) -> io::Result<()> {
        let mut center = mob.pose.pos;
        center[1] += mob.dimensions()[1] * 0.5;
        let radius = 3. + mob.brain.rng().next_float() * 2.;
        self.apply_wind(
            chunks,
            live,
            ground,
            flow,
            Burst {
                center,
                radius,
                breeze: None,
            },
        )
    }

    pub(super) fn apply_wind(
        &self,
        chunks: &mut Chunks,
        live: &TickWorld,
        ground: &ground::Ground,
        flow: Option<&liquid::Simulation>,
        Burst {
            center,
            radius,
            breeze,
        }: Burst,
    ) -> io::Result<()> {
        if !(1e-5..=MAX_RADIUS).contains(&radius)
            || (EntityPose {
                pos: center,
                ..Default::default()
            })
            .validate()
            .is_err()
        {
            return Ok(());
        }
        let [x, _, z] = center.map(|v| v.floor() as i32 >> 4);
        let mut gust = self.wind_gust(chunks, live, center, radius);
        if !gust.loaded(ChunkPos::new(x, z)) {
            return Ok(());
        }
        if let Some(circuit) = self.circuit.upgrade()
            && let Some(power) = circuit.get()
        {
            power.game_event(chunks, center, "minecraft:explode", None);
        }
        // Canvas draws the ray strengths and shuffle from Level.random,
        // separately from the dying mob. Use the native independent stream.
        let blocks = positions(center, radius, &mut reward_random()?, |p| {
            if !(-64..320).contains(&p[1]) {
                return Cell::Stop;
            }
            gust.read(p)
                .and_then(|id| self.registry.block_state(id))
                .map_or(Cell::Stop, |s| classify(&s.name))
        });
        gust.count = blocks.len();
        let strength = if breeze == Some(false) {
            f64::from(1.22f32)
        } else {
            1.
        };
        self.push_mobs(&gust, strength);
        self.push_shots(&gust, strength);
        self.push_tnt(&gust, strength);
        if let Some(breeze) = breeze {
            // Wind-charge explosions do not affect ItemEntity, even with
            // mobGriefing enabled. Experience orbs are still pushed.
            ground.wind_projectile(&gust, chunks, live, strength);
            self.players.wind_projectile(&gust, live, breeze);
            if breeze && !self.clock.rules().mob_griefing {
                return Ok(());
            }
        } else {
            ground.wind_charged(&gust, chunks, live, self.clock.rules().mob_griefing);
            self.players.wind_charged(&gust, live);
        }
        drop(gust);

        // Re-read each state since an earlier lever can power a later gate.
        for pos in blocks {
            let Some(loaded) = chunks.get_mut(&cell(pos)) else {
                continue;
            };
            if loaded.writing.strong_count() != 0 {
                continue;
            }
            let [bx, by, bz] = pos;
            let id = {
                let chunk = loaded.chunk.read().unwrap();
                chunk
                    .block(bx, by, bz)
                    .and_then(|s| self.registry.block_id(s))
            };
            let Some(state) = id.and_then(|id| self.registry.block_state(id)) else {
                continue;
            };
            if state.name.ends_with("candle") || state.name.ends_with("candle_cake") {
                if farming::douse_candle(self, loaded, pos)?
                    && let Some(flow) = flow
                {
                    flow.notify(chunks, ground, pos)?;
                }
            } else if state.name == "minecraft:bell" {
                self.ring_bell(chunks, pos, crate::redstone::direction(state), None, None);
            } else if let Some(circuit) = flow.and_then(|f| f.circuit.get()) {
                circuit.wind_switch(chunks, ground, pos, state)?;
            }
        }
        Ok(())
    }

    fn wind_gust(&self, chunks: &Chunks, live: &TickWorld, center: Point, radius: f32) -> Gust<'_> {
        // A ray reaches at most 10.1 blocks. An entity within 2r and its
        // exposure samples fit in the source chunk and its eight neighbours.
        let [x, _, z] = center.map(|v| v.floor() as i32 >> 4);
        let mut terrain = HashMap::with_capacity(9);
        for cx in x - 1..=x + 1 {
            for cz in z - 1..=z + 1 {
                let key = ChunkPos::new(cx, cz);
                if let Some(loaded) = chunks.get(&key)
                    && loaded.editable
                    && !loaded.copied
                    && live.owns(key)
                {
                    terrain.insert(key, loaded.chunk.read().unwrap().clone());
                }
            }
        }
        Gust {
            center,
            radius,
            count: 0,
            excluded: None,
            registry: &self.registry,
            legacy_blast: self.combat_settings().use_legacy_blast_protection,
            disable_player_knockback: self.environment.disable_explosion_knockback,
            exposure_cache: self.environment.optimize_explosions.then(Default::default),
            terrain,
        }
    }

    fn push_shots(&self, gust: &Gust<'_>, strength: f64) {
        // Same publication order as tick_shots. discard_pearls cannot remove
        // a flight between this snapshot and commit. No registry queries or
        // roster access while holding the shot mutex.
        if self.shots.lock().unwrap().is_empty() {
            return;
        }
        let owners = self.players.shot_owners();
        let _checkpoint = self.rewards.read().unwrap();
        let groups = {
            let shots = self.shots.lock().unwrap();
            gust.terrain
                .keys()
                .filter_map(|cell| shots.get(cell).map(|g| (*cell, g.clone())))
                .collect::<Vec<_>>()
        };
        let mut updated = Vec::new();
        for (cell, mut group) in groups {
            let mut changed = false;
            for i in 0..group.len() {
                let flight = &group[i];
                if !gust.affects(flight.shot.id, flight.shot.uuid) || flight.shot.kind.wind() || !flight.can_push(|id| owners.contains_key(&id)) {
                    continue;
                }
                // Wind charges ignore pushes. Other supported projectiles
                // preserve the shooter and use the default eye height.
                let pos = flight.shot.pose.pos;
                let mut eye = pos;
                eye[1] += f64::from(0.25f32 * 0.85);
                if let Some(impulse) = gust.scaled_impulse(pos, eye, flight.shot.body(), strength) {
                    Arc::make_mut(&mut group)[i]
                        .shot
                        .push_from_explosion(impulse);
                    changed = true;
                }
            }
            if changed {
                updated.push((cell, group));
            }
        }
        if !updated.is_empty() {
            self.shots.lock().unwrap().extend(updated);
        }
    }

    fn push_mobs(&self, gust: &Gust<'_>, strength: f64) {
        // Owners are the only writers for these cells. Keep collision
        // sampling outside the publication lock shared with other regions.
        let groups = {
            let state = self.state.lock().unwrap();
            gust.terrain
                .keys()
                .filter_map(|cell| state.by_chunk.get(cell).map(|group| (*cell, group.clone())))
                .collect::<Vec<_>>()
        };
        let mut updated = Vec::new();
        for (cell, mut group) in groups {
            let mut changed = false;
            for i in 0..group.len() {
                let mob = &group[i];
                if mob.health <= 0. || mob.kind == Kind::Shulker {
                    continue;
                }
                let pos = mob.pose.pos;
                let scale = strength * mob.explosion_multiplier();
                if let Some(impulse) = gust.scaled_impulse(pos, mob.eyes(), mob.body(pos), scale) {
                    let mob = &mut Arc::make_mut(&mut group)[i];
                    mob.brain.impulse_revision = mob.brain.impulse_revision.wrapping_add(1);
                    push(&mut mob.pose.motion, impulse);
                    changed = true;
                }
            }
            if changed {
                updated.push((cell, group));
            }
        }
        if !updated.is_empty() {
            self.state.lock().unwrap().by_chunk.extend(updated);
        }
    }
}

impl World {
    pub(in crate::play) fn mace_wind_burst(
        &self,
        center: Point,
        radius: f32,
        attacker: i32,
        strength: f64,
    ) -> io::Result<bool> {
        if self.mobs.get().is_none() {
            return Ok(false);
        }
        let mobs = self.mobs.clone();
        let origin = cell(center.map(|v| v.floor() as i32));
        let live = self.live.clone();
        self.dispatch(origin, RequestMode::Resident, move |chunks: &mut Chunks| {
            let sim = mobs.get().unwrap();
            let gust = sim.wind_gust(chunks, &live, center, radius);
            if !gust.loaded(origin) {
                return false;
            }
            sim.push_mobs(&gust, strength);
            sim.players
                .mace_wind_burst(&gust, &live, attacker, strength);
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::LegacyRandomSource;

    const CENTER: Point = [0.5, 64.5, 0.5];

    fn fixture(wall: i32, [x, y, z]: Pos) -> &'static str {
        if y < 64 {
            "minecraft:stone"
        } else if x == 1 && y < 64 + wall && (wall != 1 || z == 0) {
            if wall == 3 {
                "minecraft:bedrock"
            } else {
                "minecraft:stone"
            }
        } else {
            "minecraft:air"
        }
    }

    #[test]
    fn wind_charge_ray_selection_matches_canvas() {
        // ServerExplosion.explode, radius 4, RandomSource.create(13), no
        // plugin edits. One stone, a low stone wall, then a bedrock wall.
        for (wall, count) in [(0, 500), (1, 501), (2, 523), (3, 426)] {
            let blocks = positions(CENTER, 4., &mut LegacyRandomSource::new(13), |p| {
                classify(fixture(wall, p))
            });
            assert_eq!(blocks.len(), count, "wall={wall}");
            assert_eq!(blocks.iter().collect::<HashSet<_>>().len(), count);
        }
        assert!(
            positions(CENTER, 4., &mut LegacyRandomSource::new(13), |_| classify(
                "minecraft:barrier"
            ))
            .is_empty()
        );
    }

    fn loaded_fixture(registry: &RegistrySnapshot, wall: i32, radius: f32) -> Gust<'_> {
        let key = ChunkPos::new(0, 0);
        let mut chunk = ChunkData::new_flat(
            key,
            0,
            5,
            &[(64, BlockState::new("minecraft:stone"))],
            "minecraft:plains",
        )
        .unwrap();
        for z in 0..16 {
            for y in 64..64 + wall {
                chunk
                    .set_block(1, y, z, BlockState::new(fixture(wall, [1, y, z])))
                    .unwrap();
            }
        }
        Gust {
            center: CENTER,
            radius,
            count: 0,
            excluded: None,
            registry,
            legacy_blast: false,
            disable_player_knockback: false,
            exposure_cache: None,
            terrain: HashMap::from([(key, Arc::new(chunk))]),
        }
    }

    #[test]
    fn damaging_blast_scales_mob_impulse_using_the_configured_resistance() -> io::Result<()> {
        use crate::attributes::Key;
        use crate::nbt::Tag;
        use crate::player_data::Item;

        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let mut gust = loaded_fixture(&registry, 0, 4.);
        let feet = [3., 64.5, 3.];
        let mut mob = Mob::new(
            1,
            Kind::Zombie,
            EntityPose {
                pos: feet,
                ..Default::default()
            },
            true,
        )?;
        let (power, diameter) = gust.blast_exposure(feet, mob.body(feet)).unwrap();
        let damage = blast_damage(power, diameter);
        let unscaled = gust.mob_blast_impulse(&mob, power);
        let strength = length(unscaled);
        assert!(strength > 0. && damage > 1.);

        mob.attributes.set(Key::Explosion, 0.25);
        assert!((length(gust.mob_blast_impulse(&mob, power)) / strength - 0.75).abs() < 1e-7);
        gust.legacy_blast = true;
        assert_eq!(gust.mob_blast_impulse(&mob, power), unscaled);

        for (slot, id) in [(2, "minecraft:iron_boots"), (5, "minecraft:iron_helmet")] {
            let mut armor = Item::new(id, 1)?;
            armor.set_exact_levels(
                "minecraft:enchantments",
                [("minecraft:blast_protection", Tag::Int(3))]
                    .into_iter()
                    .collect(),
            );
            mob.plugin_equipment.get_or_insert_with(Default::default)[slot] = Some(Some(armor));
        }
        // Legacy takes the strongest piece. Modern adds both pieces to the
        // base attribute and clamps full resistance.
        assert!((length(gust.mob_blast_impulse(&mob, power)) / strength - 0.55).abs() < 1e-7);
        gust.legacy_blast = false;
        assert_eq!(gust.mob_blast_impulse(&mob, power), [0.; 3]);
        assert_eq!(
            gust.impact(feet, mob.eyes(), mob.body(feet), mob.explosion_multiplier()),
            Some((damage, [0.; 3]))
        );
        Ok(())
    }

    #[test]
    fn dragon_respawn_block_blast_uses_parent_exposure_and_part_distance() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let terrain = (-1..=1)
            .flat_map(|x| {
                (-1..=1).map(move |z| {
                    let key = ChunkPos::new(x, z);
                    (
                        key,
                        Arc::new(ChunkData::new_flat(key, 0, 5, &[], "minecraft:plains").unwrap()),
                    )
                })
            })
            .collect::<HashMap<_, _>>();
        for water in [false, true] {
            let block = BlastSource::Block { prior: 0, water };
            let gust = Gust {
                center: [8., 65., 8.],
                radius: block.power(),
                count: 0,
            excluded: None,
                registry: &registry,
                legacy_blast: false,
                disable_player_knockback: false,
                exposure_cache: None,
                terrain: terrain.clone(),
            };
            let mut body = crate::play::world::Dragon::test_body([8., 65., 8.]);
            body.parts[0] = [10., 65., 8.];
            body.parts[1] = [13., 65., 8.];
            body.parts[2] = [24., 65., 8.];
            assert_eq!(gust.exposure(body.body_box()), Some(1.));
            let damage = gust.dragon_damage(&body).unwrap();
            assert!((damage[0].unwrap() - 51.4).abs() < 1e-4, "{damage:?}");
            assert_eq!(damage[1], Some(27.25));
            assert_eq!(damage[2], None);

            body.pose.pos = [8., 76., 8.];
            assert!(gust.dragon_damage(&body).is_none());
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn stacked_exposures_bound_item_and_tnt_cart_motion() -> io::Result<()> {
        use crate::drops::GroundItem;
        use crate::player_data::Item;

        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let gust = loaded_fixture(&registry, 0, 4.);
        let cart_pose = EntityPose {
            pos: CENTER,
            ..Default::default()
        };
        let mut cart = Boat::new(1, [1; 16], Boat::TNT_CART, cart_pose);
        let mut item = GroundItem::new(
            2,
            [2; 16],
            Item::new("minecraft:stone", 1)?,
            CENTER,
            [0.; 3],
            &registry,
        )?;
        for _ in 0..50 {
            let [x, y, z] = CENTER;
            let eye = [x, y + f64::from(0.7f32 * 0.85), z];
            let (damage, impulse) = gust.impact(CENTER, eye, cart.body(), 1.).unwrap();
            assert!(damage.is_finite() && damage > 0.);
            push(&mut cart.pose.motion, impulse);
            let eye = [x, y + 0.125, z];
            let impulse = gust.scaled_impulse(CENTER, eye, item.bounds(), 1.).unwrap();
            item.explosion("minecraft:explosion", 1., impulse, true);
        }
        assert!(cart.pose.validate().is_ok());
        assert_eq!(cart.pose.motion, [0., MAX_COMPONENT, 0.]);
        assert_eq!(item.motion(), [0., MAX_COMPONENT, 0.]);
        Ok(())
    }

    #[test]
    #[ignore = "requires Canvas registry and fluids snapshots"]
    fn mace_wind_burst_pushes_nearby_mob_and_player_without_damaging_attacker() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let fluids = Arc::new(Fluids::load(crate::fluids::VANILLA_FLUIDS, &registry)?);
        let (mut world, executor) = World::open(directory.path(), TickRate::new(50.).unwrap())?;
        let roster = Roster::default();
        let players = roster.entities();
        world.registry = Some(registry.clone());
        world.effects.attach(players.clone())?;
        world.install_ground(
            directory.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        world.time = Some(time::Time::start(
            directory.path(),
            &registry,
            &world,
            None,
        )?);
        world.install_fluids(fluids);
        world.install_circuit(false, 1_000_000, None);
        world.install_mobs(
            directory.path(),
            registry,
            players.clone(),
            &PlaySettings::default(),
            false,
        )?;
        let origin = world.spawn().chunk();
        let (_view, _) = world.watch(origin)?;
        let center = [
            f64::from(origin.x) * 16. + 4.5,
            200.,
            f64::from(origin.z) * 16. + 8.5,
        ];
        let reserve = |name: &str, uuid: [u8; 16], pos: Point| -> io::Result<roster::Slot> {
            let slot = roster
                .reserve(
                    &world,
                    &Profile {
                        name: name.into(),
                        id: uuid,
                        properties: Vec::new(),
                    },
                )?
                .unwrap();
            let mut pose = world.spawn();
            pose.pos = pos;
            slot.stage(
                pose,
                Default::default(),
                GameMode::Survival,
                Default::default(),
            );
            slot.set_mob_active(true);
            Ok(slot)
        };
        let [x, y, z] = center;
        let attacker = reserve("Alex", [1; 16], center)?;
        let nearby = reserve("Steve", [2; 16], [x + 2., y, z])?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while players.shot_owners().len() != 2 {
            assert!(Instant::now() < deadline, "players did not publish");
            std::thread::sleep(Duration::from_millis(2));
        }
        let control = world.live.control(origin).unwrap();
        control.post(crate::tick::Action::Pause).unwrap();
        world.call(origin, |_| ())?;
        world.call(origin, |_| ())?;
        assert!(control.is_frozen());

        let mobs = world.mobs.clone();
        let ids = world.call(origin, move |_: &mut Chunks| -> io::Result<[i32; 2]> {
            let sim = mobs.get().unwrap();
            let near = sim.spawn(Kind::Pig, [x, y, z - 2.], false)?;
            let far = sim.spawn(Kind::Pig, [x + 8., y, z], false)?;
            let ids = [near.id, far.id];
            let mut state = sim.state.lock().unwrap();
            state.insert(near);
            state.insert(far);
            Ok(ids)
        })??;
        assert!(world.mace_wind_burst(center, 3.5, attacker.id, 1.75)?);
        let sim = world.mobs.get().unwrap();
        let group = sim.state.lock().unwrap().by_chunk[&origin].clone();
        let [near, far] = ids.map(|id| group.iter().find(|mob| mob.id == id).unwrap());
        assert_eq!([near.health, far.health], [10., 10.]);
        assert_eq!(near.brain.impulse_revision, 1);
        assert!(near.pose.motion[1] > 0. && near.pose.motion[2] < 0.);
        assert_eq!(far.pose.motion, [0.; 3]);

        assert!(attacker.effects.blasts()?.is_empty());
        assert!(
            attacker
                .effects
                .deliveries(false)?
                .all(|(packet, _)| packet.id != 36)
        );
        let blasts = nearby.effects.blasts()?;
        assert_eq!(blasts.len(), 1);
        let blast = &blasts[0];
        assert_eq!(blast.damage, 0.);
        assert_eq!(blast.wind_point, None);
        assert_eq!(blast.pushed.id, 36);
        let [vx, vy, vz] = blast.velocity().unwrap();
        assert!(vx > 0. && vy > 0.);
        assert_eq!(vz, 0.);
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn wind_charge_exposure_and_impulse_match_canvas() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let body = CollisionBox {
            min: [2.2, 64., 1.75],
            max: [2.8, 65.8, 2.35],
        };
        for (wall, exposure) in [(0, 1.), (1, 1. / 9.), (2, 0.), (3, 0.)] {
            let gust = loaded_fixture(&registry, wall, 4.);
            // ServerExplosion.getSeenFraction, including the one exposed
            // corner of the target's box in the single stone case.
            assert_eq!(gust.exposure(body), Some(exposure));
            let eye = [2.5, 65.62, 2.05];
            let velocity = gust.impulse([2.5, 64., 2.05], eye, body).unwrap();
            assert_eq!(
                gust.scaled_impulse([2.5, 64., 2.05], eye, body, 0.5),
                Some(velocity.map(|d| d * 0.5))
            );
            assert_eq!(velocity[1] > 0., exposure > 0.);
            assert_eq!(gust.impulse([8.5, 64.5, 0.5], eye, body), Some([0.; 3]));
            assert_eq!(gust.impulse([8.6, 64.5, 0.5], eye, body), None);
            assert_eq!(gust.impulse([-0.5, 64., 2.05], eye, body), None);
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires JDK 25, the vanilla registry snapshot and assembled Canvas"]
    fn wind_charge_explosion_matches_canvas() -> io::Result<()> {
        let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
        let dir = tempfile::tempdir()?;
        let trace = dir.path().join("wind.txt");
        let run = std::process::Command::new(if cfg!(windows) {
            "gradlew.bat"
        } else {
            "./gradlew"
        })
        .args([
            "--quiet",
            "--no-configuration-cache",
            "--console=plain",
            "-I",
            "parity/effects/wind.gradle",
            ":canvas-server:rustoliaWind",
        ])
        .arg(format!("-PrustoliaTrace={}", trace.display()))
        .output()?;
        assert!(
            run.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );

        let text = std::fs::read_to_string(trace)?;
        let mut entries = HashSet::new();
        for row in text.lines() {
            let mut fields = row.split_whitespace();
            let wall: i32 = fields.next().unwrap().parse().unwrap();
            let seed: i64 = fields.next().unwrap().parse().unwrap();
            let radius: f32 = fields.next().unwrap().parse().unwrap();
            let count: usize = fields.next().unwrap().parse().unwrap();
            let impulse: Point = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
            assert!(fields.next().is_none() && entries.insert((wall, seed)));
            let blocks = positions(CENTER, radius, &mut LegacyRandomSource::new(seed), |p| {
                classify(fixture(wall, p))
            });
            assert_eq!(blocks.len(), count, "{row}");
            let gust = loaded_fixture(&registry, wall, radius);
            let body = CollisionBox {
                min: [2.2, 64., 1.75],
                max: [2.8, 65.8, 2.35],
            };
            let got = gust
                .impulse([2.5, 64., 2.05], [2.5, 65.62, 2.05], body)
                .unwrap();
            assert_eq!(got.map(f64::to_bits), impulse.map(f64::to_bits), "{row}");
        }
        assert_eq!(entries.len(), 12);
        Ok(())
    }
}
