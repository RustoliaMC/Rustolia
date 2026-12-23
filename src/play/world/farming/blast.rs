//! Block, crystal, TNT and Creeper explosions after the owner has removed the source.
//! The ray walk and drop aggregation adapt Pumpkin-MC/Pumpkin 417e282,
//! crates/pumpkin-core/src/world/explosion.rs (Pumpkin contributors, GPL-3.0).
//! Modified for Rustolia on 2026-12-14.
//! Keep Canvas's float operations, shuffled list and callback ordering.
use super::*;
use crate::random::RandomSource;

pub(super) mod containers;

pub(in crate::play::world) const MAX_RADIUS: f32 = 16.;
pub(in crate::play::world) const MAX_TNT_POWER: f32 = 128.;

/// Respawn blocks and crystals use BLOCK. Creepers instead use MOB,
/// whose block phase depends on mobGriefing and mobExplosionDropDecay.
#[derive(Clone, Copy)]
pub(in crate::play) enum BlastSource<'a> {
    Pillar,
    Plugin {
        source: Option<PluginExplosionSource>,
        sulfur_cube: Option<i32>,
        radius: f32,
        fire: bool,
        terrain: bool,
        visual: bool,
    },
    Tnt {
        source: crate::play::TntSource,
        used_portal: bool,
        owner: Option<[u8; 16]>,
        radius: f32,
        fire: bool,
        visual: bool,
    },
    Block {
        prior: u32,
        water: bool,
    },
    Fireball {
        shot: &'a crate::play::FireballHit,
        radius: f32,
        fire: bool,
        terrain: bool,
        visual: bool,
    },
    Creeper {
        entity: i32,
        uuid: [u8; 16],
        pose: crate::auxiliary::EntityPose,
        health: f32,
        powered: bool,
        radius: f32,
        fire: bool,
        terrain: bool,
        visual: bool,
    },
    Crystal {
        entity: i32,
        uuid: [u8; 16],
        showing_base: bool,
        attacker: i32,
        radius: f32,
        fire: bool,
    },
}

impl BlastSource<'_> {
    pub(in crate::play::world) fn wither(self) -> bool {
        matches!(self, Self::Fireball { shot, .. } if shot.wither.is_some() || shot.spawn)
    }

    // Explosion.getIndirectSourceEntity follows a primed TNT or projectile
    // owner. Damaging a crystal does not make the attacker its owner.
    fn heart_breaker(self, sim: &mobs::Simulation) -> Option<[u8; 16]> {
        let uuid = match self {
            Self::Tnt { owner, .. } => owner?,
            Self::Plugin { source: Some(source), .. } => source.causing?.1,
            Self::Fireball { shot, .. } if shot.owner > 0 => shot.shooter,
            _ => return None,
        };
        let player = sim.players.state(sim.players.current_id(uuid)?)?;
        matches!(player.mode, GameMode::Survival | GameMode::Adventure).then_some(uuid)
    }

    pub(in crate::play) fn plugin_source(self) -> Option<PluginExplosionSource> {
        match self {
            Self::Plugin { source, .. } => source,
            _ => None,
        }
    }

    pub(in crate::play) fn keeps_blocks(self) -> bool {
        matches!(
            self,
            Self::Creeper { terrain: false, .. }
                | Self::Fireball { terrain: false, .. }
                | Self::Plugin { terrain: false, .. }
        )
    }

    pub(in crate::play::world) fn power(self) -> f32 {
        match self {
            Self::Block { .. } | Self::Pillar => 5.,
            Self::Tnt { radius, .. }
            | Self::Crystal { radius, .. }
            | Self::Creeper { radius, .. }
            | Self::Fireball { radius, .. }
            | Self::Plugin { radius, .. } => radius,
        }
    }

    fn valid_power(self) -> bool {
        let power = self.power();
        power.is_finite()
            && power >= 0.
            && (power <= MAX_RADIUS || matches!(self, Self::Tnt { .. } | Self::Fireball { .. }))
    }

    fn fire(self) -> bool {
        matches!(
            self,
            Self::Block { .. }
                | Self::Tnt { fire: true, .. }
                | Self::Creeper { fire: true, .. }
                | Self::Fireball { fire: true, .. }
                | Self::Crystal { fire: true, .. }
                | Self::Plugin { fire: true, .. }
        )
    }

    pub(in crate::play::world) fn prime_source(
        self,
        center: [f64; 3],
    ) -> (crate::play::TntCause, Option<[u8; 16]>) {
        use crate::play::TntCause;
        match self {
            Self::Pillar | Self::Block { .. } | Self::Plugin { .. } => {
                let cause = TntCause::Block(center.map(|n| n.floor() as i32));
                (cause, self.plugin_source().and_then(|source| source.causing.map(|(_, uuid)| uuid)))
            }
            Self::Crystal {
                entity,
                uuid,
                showing_base,
                ..
            } => (
                TntCause::Crystal((entity, uuid, center, showing_base)),
                None,
            ),
            Self::Creeper {
                entity,
                uuid,
                pose,
                health,
                powered,
                radius,
                ..
            } => (
                TntCause::Creeper(crate::play::CreeperSource {
                    id: entity,
                    uuid,
                    pose,
                    health,
                    powered,
                    radius,
                }),
                Some(uuid),
            ),
            Self::Tnt { source, owner, .. } => (TntCause::Tnt(source), owner),
            Self::Fireball { shot, .. } => (
                TntCause::Fireball(Box::new(shot.clone())),
                (shot.owner > 0).then_some(shot.shooter),
            ),
        }
    }
}

struct Cell {
    loss: f32,
    destroyable: bool,
    added: bool,
}

fn affected(
    patch: &Patch<'_>,
    center: [f64; 3],
    source: BlastSource,
    random: &mut impl RandomSource,
) -> Vec<Pos> {
    let mut cells = HashMap::new();
    let mut positions = Vec::new();
    let height = patch.sim.dimension.build_range();
    for step in mobs::explosion_rays() {
        let mut point = center;
        let mut power = source.power() * (0.7 + random.next_float() * 0.6);
        while power > 0. {
            let pos @ [x, y, z] = point.map(|v| v.floor() as i32);
            if !height.contains(&y) {
                break;
            }
            let cached = cells.entry(pos).or_insert_with(|| {
                let state = patch.terrain.get(&cell(pos))?.block(x, y, z)?;
                if let BlastSource::Tnt { source: cart, .. } = source
                    && cart.minecart
                    && cart.fuse >= 0
                    && [
                        Some(state),
                        patch.terrain.get(&cell(pos))?.block(x, y + 1, z),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|s| {
                        patch
                            .registry
                            .block_id(s)
                            .and_then(|id| patch.registry.block_state(id))
                            .is_some_and(|s| crate::redstone::rail::rail(&s.name))
                    })
                {
                    // MinecartTNT returns zero resistance for both a rail
                    // and the block beneath it, and preserves both.
                    return Some(Cell {
                        loss: 0.3 * 0.3,
                        destroyable: false,
                        added: false,
                    });
                }
                if matches!(
                    source,
                    BlastSource::Tnt {
                        used_portal: true,
                        ..
                    }
                ) && *state.name() == "minecraft:nether_portal"
                {
                    return Some(Cell {
                        loss: 0.,
                        destroyable: false,
                        added: false,
                    });
                }
                let (mut loss, destroyable) = patch.registry.chunk_metadata(state)?.blast?;
                if !loss.is_finite() || loss < 0. {
                    return None;
                }
                if matches!(source, BlastSource::Fireball { shot, .. } if shot.wither == Some(true))
                    && !patch.registry.is_air(state)
                    && !patch
                        .sim
                        .wither_blocks
                        .immune(&state.name().to_string_lossy())
                {
                    // Stored blast loss is (resistance + 0.3) * 0.3.
                    loss = loss.min((0.8 + 0.3) * 0.3);
                }
                Some(Cell {
                    loss,
                    destroyable: destroyable && (source.fire() || !patch.registry.is_air(state)),
                    added: false,
                })
            });
            let Some(cached) = cached else {
                break;
            };
            power -= cached.loss;
            // A later ray can reach the same cell with greater power.
            // Air participates in the shuffle for fire-producing blasts.
            if power > 0. && cached.destroyable && !cached.added {
                positions.push(pos);
                cached.added = true;
            }
            power -= 0.22500001;
            for axis in 0..3 {
                point[axis] += step[axis];
            }
        }
    }
    for n in (2..=positions.len()).rev() {
        positions.swap(n - 1, random.next_bounded(n as i32) as usize);
    }
    positions.reverse();
    // KEEP bypasses interactWithBlocks (including the event's removal of
    // air from the list). An incendiary prime can still ignite air.
    if !source.keeps_blocks() {
        positions.retain(|&pos| patch.block(pos).is_some_and(|b| !patch.registry.is_air(&b)));
    }
    positions
}

// As in Pumpkin's add_or_append_stack, the original pile keeps its
// position. ItemEntity checks the full stack limit before the cap of 16.
fn add_or_append_stack(drops: &mut Vec<(Pos, Item)>, mut stack: Item, pos: Pos, limit: u8) {
    for (_, pile) in drops.iter_mut() {
        if pile.id == stack.id
            && pile.components() == stack.components()
            && u16::from(pile.count) + u16::from(stack.count) <= u16::from(limit)
        {
            let moved = stack.count.min(limit.min(16).saturating_sub(pile.count));
            pile.count += moved;
            stack.count -= moved;
        }
        if stack.count == 0 {
            return;
        }
    }
    drops.push((pos, stack));
}

// The listener may replace the entire list. Validate its coordinates against
// the editable owner snapshot before applying any part of the decision.
pub(super) fn valid_targets(
    patch: &Patch<'_>,
    owner: &TickWorld,
    edited: &[Pos],
    fraction: f32,
) -> bool {
    let height = patch.sim.dimension.build_range();
    let mut seen = HashSet::with_capacity(edited.len());
    (0.0..=1.0).contains(&fraction)
        && edited.iter().all(|&pos @ [x, y, z]| {
            let key = cell(pos);
            height.contains(&y)
                && seen.insert(pos)
                && !patch.writing.contains(&key)
                && owner.owns(key)
                && patch
                    .terrain
                    .get(&key)
                    .and_then(|c| c.block(x, y, z))
                    .is_some()
        })
}

fn targets(
    patch: &Patch<'_>,
    center: [f64; 3],
    source: BlastSource,
    blocks: Vec<Pos>,
    owner: &Arc<TickWorld>,
) -> Option<(Vec<Pos>, f32)> {
    let rules = patch.sim.clock.rules();
    let decay = match source {
        _ if source.keeps_blocks() => return Some((blocks, 1.)),
        BlastSource::Creeper { .. } | BlastSource::Fireball { .. } => {
            rules.mob_explosion_drop_decay
        }
        BlastSource::Tnt { .. }
        | BlastSource::Plugin {
            sulfur_cube: Some(_),
            ..
        } => rules.tnt_explosion_drop_decay,
        // Canvas STANDARD does not use blockExplosionDropDecay.
        BlastSource::Plugin { source: Some(source), .. } => {
            if source.tnt { rules.tnt_explosion_drop_decay } else { rules.mob_explosion_drop_decay }
        }
        BlastSource::Plugin { .. } => false,
        _ => rules.block_explosion_drop_decay,
    };
    let default = if decay && source.power() > 1. {
        1. / source.power()
    } else {
        1.
    };
    let hooked = match source {
        BlastSource::Pillar
        | BlastSource::Plugin {
            sulfur_cube: Some(_),
            ..
        } => false,
        BlastSource::Block { .. } | BlastSource::Plugin { source: None, .. } => {
            patch.sim.block_explode_events.is_some()
        }
        BlastSource::Crystal { .. }
        | BlastSource::Creeper { .. }
        | BlastSource::Fireball { .. }
        | BlastSource::Tnt { .. }
        | BlastSource::Plugin { source: Some(_), .. } => patch.sim.entity_explode_events.is_some(),
    };
    if !hooked {
        return Some((blocks, default));
    }
    let origin = center.map(|n| n.floor() as i32);
    let chunks = blocks
        .iter()
        .copied()
        .chain([origin])
        .map(cell)
        .filter_map(|key| patch.terrain.get(&key).map(|data| (key, data.clone())))
        .collect();
    let dimension = patch.sim.dimension;
    let (edited, fraction) = match source {
        BlastSource::Pillar => return Some((blocks, default)),
        BlastSource::Block { .. } | BlastSource::Plugin { source: None, .. } => {
            let prior = if let BlastSource::Block { prior, .. } = source {
                prior
            } else {
                patch.registry.block_id(&patch.block(origin)?)?
            };
            let hook = patch.sim.block_explode_events.as_ref()?;
            hook(crate::play::events::BlockExplodeEvent {
                pos: origin,
                prior,
                origin_removed: matches!(source, BlastSource::Block { .. }),
                dimension,
                decay,
                blocks,
                chunks,
                owner: owner.clone(),
            })
        }
        BlastSource::Crystal { .. }
        | BlastSource::Creeper { .. }
        | BlastSource::Fireball { .. }
        | BlastSource::Tnt { .. }
        | BlastSource::Plugin { source: Some(_), .. } => {
            let hook = patch.sim.entity_explode_events.as_ref()?;
            let (entity, uuid, showing_base, attacker, creeper, tnt) = match source {
                BlastSource::Crystal {
                    entity,
                    uuid,
                    showing_base,
                    attacker,
                    ..
                } => (entity, uuid, showing_base, attacker, None, None),
                BlastSource::Creeper {
                    entity,
                    uuid,
                    pose,
                    health,
                    powered,
                    radius,
                    ..
                } => (
                    entity,
                    uuid,
                    false,
                    -1,
                    Some((pose, health, powered, radius)),
                    None,
                ),
                BlastSource::Tnt { source, .. } => (
                    source.id,
                    source.uuid,
                    false,
                    source.player,
                    None,
                    Some(source),
                ),
                BlastSource::Fireball { shot, .. } => {
                    (shot.id, shot.uuid, false, shot.owner, None, None)
                }
                BlastSource::Plugin { source: Some(source), .. } => (source.id, source.uuid, false, -1, None, None),
                BlastSource::Pillar | BlastSource::Block { .. } | BlastSource::Plugin { source: None, .. } => {
                    return None;
                }
            };
            hook(crate::play::events::EntityExplodeEvent {
                plugin_source: source.plugin_source().is_some(),
                fireball: match source {
                    BlastSource::Fireball { shot, .. } => Some(shot.clone()),
                    _ => None,
                },
                creeper,
                tnt,
                dragon: None,
                radius: source.power(),
                entity,
                uuid,
                showing_base,
                attacker,
                center,
                dimension,
                decay,
                blocks,
                chunks,
                owner: owner.clone(),
            })
        }
    }?;
    valid_targets(patch, owner, &edited, fraction).then_some((edited, fraction))
}

pub(in crate::play::world) fn detonate(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: &liquid::Simulation,
    origin: Pos,
    prior: u32,
    water: bool,
) -> io::Result<()> {
    explode(
        sim,
        chunks,
        ground,
        Some(flow),
        origin.map(|n| f64::from(n) + 0.5),
        BlastSource::Block { prior, water },
    )
}

#[allow(clippy::too_many_arguments)]
pub(in crate::play::world) fn crystal(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    center: [f64; 3],
    crystal: &mobs::Crystal,
    attacker: i32,
    (radius, fire): (f32, bool),
) -> io::Result<()> {
    explode(
        sim,
        chunks,
        ground,
        flow,
        center,
        BlastSource::Crystal {
            entity: crystal.id,
            uuid: crystal.uuid,
            showing_base: crystal.showing_base,
            attacker,
            radius,
            fire,
        },
    )
}

pub(in crate::play::world) fn explode(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    center: [f64; 3],
    source: BlastSource,
) -> io::Result<()> {
    run_explosion(sim, chunks, ground, flow, center, source).map(|_| ())
}

#[allow(clippy::too_many_arguments)]
pub(in crate::play::world) fn explode_plugin(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    center: [f64; 3],
    radius: f32,
    fire: bool,
    terrain: bool,
    source: Option<PluginExplosionSource>,
) -> io::Result<bool> {
    let terrain = terrain && source.is_none_or(|source| source.tnt || sim.clock.rules().mob_griefing);
    run_explosion(
        sim,
        chunks,
        ground,
        flow,
        center,
        BlastSource::Plugin {
            source,
            sulfur_cube: None,
            radius,
            fire,
            terrain,
            visual: true,
        },
    )
}

fn restrict_terrain(patch: &mut Patch<'_>, owner: &TickWorld, source: BlastSource) {
    if source.power() > MAX_RADIUS
        || matches!(
            source,
            BlastSource::Plugin {
                sulfur_cube: None,
                ..
            }
        )
    {
        patch.terrain.retain(|&key, _| {
            !patch.writing.contains(&key) && owner.owns_full_columns(std::iter::once(key))
        });
    }
}

fn run_explosion(
    sim: &mobs::Simulation,
    chunks: &mut Chunks,
    ground: &ground::Ground,
    flow: Option<&liquid::Simulation>,
    center: [f64; 3],
    source: BlastSource,
) -> io::Result<bool> {
    if !source.valid_power()
        || (crate::auxiliary::EntityPose {
            pos: center,
            ..Default::default()
        })
        .validate()
        .is_err()
    {
        return Ok(false);
    }
    if matches!(
        source,
        BlastSource::Plugin {
            sulfur_cube: None,
            terrain: true,
            ..
        }
    ) && sim.clock.rules().block_drops
        && sim.loot.is_none()
    {
        return Err(invalid("plugin explosion loot tables unavailable"));
    }
    let owner = sim
        .owner
        .upgrade()
        .ok_or_else(|| invalid("explosion owner stopped"))?;
    // ServerExplosion emits the game event before the ray walk, victim
    // damage and any listener veto of the affected block list.
    if let Some(circuit) = sim.circuit.upgrade()
        && let Some(power) = circuit.get()
    {
        power.blast_event(chunks, sim, center, source);
    }
    let mut patch = Patch::new(sim, chunks, ground);
    restrict_terrain(&mut patch, &owner, source);
    let mut random = reward_random()?;
    // At a water-protected anchor the very first sample exhausts all
    // 1352 rays. The entity hit and BlockExplodeEvent still occur.
    let positions = if matches!(source, BlastSource::Block { water: true, .. }) {
        Vec::new()
    } else {
        affected(&patch, center, source, &mut random)
    };
    // ServerExplosion.hurtEntities precedes EntityExplodeEvent. A veto
    // suppresses block destruction and the visual, but preserves the hit.
    let mut gust = sim.resolve_blast(
        chunks,
        &owner,
        ground,
        flow,
        center,
        source,
        positions.len(),
    )?;
    // LivingEntity.createWitherRose runs during hurtEntities. Keep the ray
    // walk above, but never publish a pre-rose terrain snapshot over it.
    if source.wither() {
        patch = Patch::new(sim, chunks, ground);
        restrict_terrain(&mut patch, &owner, source);
    }
    let result = targets(&patch, center, source, positions, &owner);
    let mut delivery = source;
    if let BlastSource::Creeper { visual, .. }
    | BlastSource::Tnt { visual, .. }
    | BlastSource::Fireball { visual, .. }
    | BlastSource::Plugin { visual, .. } = &mut delivery
    {
        *visual = result.is_some();
        if let Some((blocks, _)) = &result {
            gust.count = blocks.len();
        }
        sim.players.damaging_blast(&gust, &owner, delivery);
    }
    let Some((blocks, fraction)) = result else {
        return Ok(false);
    };
    let rules = sim.clock.rules();
    let drops_enabled = rules.block_drops;
    let mut infestation = Vec::new();
    let mut effects = Vec::new();
    let mut drops = Vec::new();
    let mut loot_random = reward_random()?;
    for &pos in &blocks {
        if source.keeps_blocks() {
            break;
        }
        let Some(state) = patch.block(pos) else {
            continue;
        };
        if patch.registry.is_air(&state)
            || patch.writing.contains(&cell(pos))
            || *state.name() == "minecraft:moving_piston"
        {
            continue;
        }
        let Some(meta) = patch.registry.chunk_metadata(&state) else {
            continue;
        };
        if meta.has_block_entity {
            // A missing or unsupported inventory must remain intact. Only
            // approved targets may resolve an unopened structure loot roll.
            match containers::destroy(
                &mut patch,
                chunks,
                pos,
                &state,
                BlockState::new("minecraft:air"),
                Some((&mut loot_random, fraction)),
            ) {
                Ok(Some(removal)) => {
                    if let Some(effect) = removal.effect {
                        effects.push((pos, effect));
                    }
                    if drops_enabled {
                        if *state.name() == crate::chunk::heart::ID
                            && state.property("natural").is_some_and(|v| *v == "true")
                            && let Some(uuid) = source.heart_breaker(sim)
                        {
                            let points = precipitation::with_level_random(|r| {
                                Ok(r.next_int_inclusive(20, 24))
                            })?;
                            patch.batch.experience.push((
                                pos.map(|n| f64::from(n) + 0.5),
                                points,
                                crate::experience::OrbOrigin::BlockBreak(Some(uuid)),
                            ));
                        }
                        for (item, limit) in removal.loot {
                            add_or_append_stack(&mut drops, item, pos, limit);
                        }
                    }
                }
                Ok(None) => (),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::InvalidData | io::ErrorKind::NotFound
                    ) => {}
                Err(error) => return Err(error),
            }
            continue;
        }
        let Some(terrain) = patch
            .terrain
            .get(&cell(pos))
            .filter(|data| data.bed_space(pos))
        else {
            continue;
        };
        if *state.name() == mobs::tnt::ID {
            // TntBlock.wasExploded shortens the fuse without the usual
            // ignition sound. A cancelled prime leaves the block intact.
            let primed = if rules.tnt_explodes {
                let (cause, owner) = source.prime_source(center);
                if sim
                    .tnt_event(terrain, pos, crate::play::TntAction::Explosion(cause))
                    .is_none()
                {
                    continue;
                }
                Some(sim.new_tnt(pos, owner, true)?)
            } else {
                None
            };
            if patch.set(pos, BlockState::new("minecraft:air"))? {
                patch
                    .batch
                    .notify_neighbors
                    .push(patch.batch.edits.len() - 1);
                patch.batch.tnt.extend(primed);
            }
            continue;
        }
        let partner = crate::chunk::Bed::from_half(pos, &state).and_then(|bed| {
            let other = bed.partner(pos)?;
            bed.matches(other, &patch.block(other)?).then_some(other)
        });
        if partner.is_some_and(|p| {
            !patch
                .terrain
                .get(&cell(p))
                .is_some_and(|data| data.bed_space(p))
                || patch.writing.contains(&cell(p))
        }) {
            continue;
        }
        let items = if drops_enabled {
            let Some(items) = sim
                .loot
                .as_ref()
                .and_then(|t| t.exploded(patch.registry, &state, &mut loot_random, fraction))
            else {
                continue;
            };
            if items
                .iter()
                .any(|i| crate::drops::stack_limit(i, patch.registry).is_err())
            {
                continue;
            }
            items
        } else {
            Vec::new()
        };
        if patch.set(pos, BlockState::new("minecraft:air"))? {
            // spawnAfterBreak precedes explosion drop decay.
            if drops_enabled && let Some(mob) = sim.stage_infestation(pos, &state)? {
                infestation.push(mob);
            }
            if let Some(other) = partner {
                patch.set(other, BlockState::new("minecraft:air"))?;
            }
            for item in items {
                let limit = crate::drops::stack_limit(&item, patch.registry)?;
                add_or_append_stack(&mut drops, item, pos, limit);
            }
        }
    }
    patch.drops.extend(
        drops
            .into_iter()
            .map(|(p, i)| (ground::Source::Block(p), i)),
    );
    if source.fire() {
        let origin = center.map(|n| n.floor() as i32);
        for pos in blocks {
            if random.next_bounded(3) == 0
                && patch.block(pos).is_some_and(|b| patch.registry.is_air(&b))
                && patch.block(offset(pos, 0)).is_some_and(|b| {
                    patch
                        .registry
                        .chunk_metadata(&b)
                        .is_some_and(|m| m.solid_render)
                })
            {
                fire::explode(&mut patch, origin, pos)?;
            }
        }
    }
    let circuit = sim.circuit.upgrade();
    patch.finish(chunks)?.publish(
        sim,
        chunks,
        ground,
        flow,
        circuit.as_ref().and_then(|c| c.get()),
    )?;
    for (pos, effect) in effects {
        effect.publish(sim, chunks, &owner, pos, Some(source))?;
    }
    for mob in infestation {
        sim.release_silverfish(chunks, mob);
    }
    Ok(true)
}

#[test]
fn listener_can_destroy_a_new_owned_block_even_when_the_ray_list_is_empty() -> io::Result<()> {
    use crate::gamerules::{Rule, Value};

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(
        root.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    let time = time::Time::start(root.path(), &registry, &world, None)?;
    time.edit_rules(
        &world,
        -1,
        vec![(Rule::BlockDrops, Value::Bool(false))],
        false,
    )?;
    world.time = Some(time);
    let added = [45, 124, 42];
    let settings = PlaySettings {
        block_explode_events: Some(Arc::new(move |event| {
            assert!(event.blocks.is_empty());
            Some((vec![added], 0.5))
        })),
        ..Default::default()
    };
    let roster = Roster::default();
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    let key = cell(added);
    let (view, _) = world.watch(key)?;
    assert!(world.set_block(&view, added, BlockState::new("minecraft:stone"))?);
    let simulation = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(key, move |chunks| -> io::Result<()> {
        let sim = simulation.get().unwrap();
        let ground = ground.get().unwrap();
        let owner = sim.owner.upgrade().unwrap();
        let patch = Patch::new(sim, chunks, ground);
        assert!(!valid_targets(&patch, &owner, &[added, [45, 400, 42]], 1.));
        assert!(!valid_targets(&patch, &owner, &[added, [20000, 64, 20000]], 1.));
        assert!(!valid_targets(&patch, &owner, &[added, added], 1.));
        drop(patch);
        assert!(explode_plugin(
            sim,
            chunks,
            ground,
            None,
            [40.5, 124.5, 40.5],
            0.,
            false,
            true,
            None,
        )?);
        let [x, y, z] = added;
        let data = chunks[&key].chunk.read().unwrap();
        assert_eq!(*data.block(x, y, z).unwrap().name(), "minecraft:air");
        Ok(())
    })??;
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn sourced_plugin_explosion_uses_entity_events_and_the_source_interaction_policy() -> io::Result<()> {
    use crate::gamerules::{Rule, Value};
    use std::sync::atomic::{AtomicU32, Ordering};

    let root = tempfile::tempdir()?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let (mut world, executor) = World::open(root.path(), TickRate::default())?;
    world.registry = Some(registry.clone());
    world.install_ground(root.path(), registry.clone(), Default::default(), Default::default())?;
    let time = time::Time::start(root.path(), &registry, &world, None)?;
    time.edit_rules(&world, -1, vec![
        (Rule::MobGriefing, Value::Bool(false)),
        (Rule::TntExplosionDropDecay, Value::Bool(true)),
        (Rule::BlockDrops, Value::Bool(false)),
    ], false)?;
    world.time = Some(time);
    let calls = Arc::new(AtomicU32::new(0));
    let settings = PlaySettings {
        entity_explode_events: Some(Arc::new({
            let calls = calls.clone();
            move |event| {
                assert!(event.plugin_source && event.decay);
                assert_eq!((event.entity, event.uuid), (17, [2; 16]));
                calls.fetch_add(1, Ordering::Relaxed);
                None
            }
        })),
        block_explode_events: Some(Arc::new(|_| panic!("sourced blast emitted a block event"))),
        ..Default::default()
    };
    let roster = Roster::default();
    world.install_mobs(root.path(), registry, roster.entities(), &settings, false)?;
    let center = [40.5, 124.5, 40.5];
    let key = cell(center.map(|n: f64| n.floor() as i32));
    let (_view, _) = world.watch(key)?;
    let simulation = world.mobs.clone();
    let ground = world.ground.clone();
    world.call(key, move |chunks| -> io::Result<()> {
        let sim = simulation.get().unwrap();
        let ground = ground.get().unwrap();
        let actor = PluginExplosionSource {
            id: 17,
            uuid: [2; 16],
            exclude: true,
            tnt: false,
            causing: Some((17, [2; 16])),
            actor: None,
            cause_actor: None,
        };
        assert!(explode_plugin(sim, chunks, ground, None, center, 0., false, true, Some(actor))?);
        assert!(!explode_plugin(sim, chunks, ground, None, center, 0., false, true,
            Some(PluginExplosionSource { tnt: true, ..actor }))?);
        assert!(explode_plugin(sim, chunks, ground, None, center, 0., false, false,
            Some(PluginExplosionSource { tnt: true, ..actor }))?);
        Ok(())
    })??;
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    executor.shutdown().unwrap();
    Ok(())
}
