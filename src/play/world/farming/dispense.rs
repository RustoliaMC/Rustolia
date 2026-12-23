//! Owner-local block effects for DispenseItemBehavior. The same publication
//! includes the source inventory even for trees extending into other chunks.
use super::*;
use crate::play::{DispenseAction, DispenseEvent, DispenseReply};
use crate::random::RandomSource;
use crate::redstone::DIRECTIONS;
use crate::thrown::Thrown;
use golem::wither::SKULL;

mod brush;
mod equipment;
#[cfg(test)]
pub(in crate::play::world) mod tests;
pub(in crate::play) use equipment::Wear;

pub(in crate::play::world) fn ejection_position(pos: Pos, face: usize) -> [f64; 3] {
    let steps = DIRECTIONS[face].map(f64::from);
    let mut start = std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + 0.7 * steps[i]);
    start[1] -= if face < 2 { 0.125 } else { 0.15625 };
    start
}

pub(in crate::play::world) fn motion(pos: Pos, face: usize) -> io::Result<([f64; 3], [f64; 3])> {
    let steps = DIRECTIONS[face].map(f64::from);
    let velocity = precipitation::with_level_random(|random| {
        let power = 0.2 + random.next_double() * 0.1;
        Ok([steps[0] * power, 0.2, steps[2] * power]
            .map(|mean| random.triangle(mean, 0.0172275 * 6.)))
    })?;
    Ok((ejection_position(pos, face), velocity))
}

const WATER: &str = "minecraft:water_bucket";
const LAVA: &str = "minecraft:lava_bucket";
const SNOW: &str = "minecraft:powder_snow_bucket";
const EMPTY: &str = "minecraft:bucket";
const MEAL: &str = "minecraft:bone_meal";
const WAX: &str = "minecraft:honeycomb";
const FUEL: &str = "minecraft:glowstone";
const PUMPKIN: &str = "minecraft:carved_pumpkin";
const BRUSH: &str = "minecraft:brush";
pub(in crate::play::world) const SHEARS: &str = "minecraft:shears";
const FLINT: &str = "minecraft:flint_and_steel";
const TNT: &str = mobs::tnt::ID;
const GLASS: &str = "minecraft:glass_bottle";
const POTION: &str = "minecraft:potion";
const STAND: &str = "minecraft:armor_stand";

fn egg_kind(stack: &Item) -> Option<crate::mobs::Kind> {
    crate::mobs::Kind::from_id(stack.id.strip_suffix("_spawn_egg")?)
}

pub(super) enum Actor {
    Stand(Box<ArmorStand>),
    Egg(Box<crate::mobs::Mob>),
    Vehicle(Box<Boat>),
    Projectile(Box<Thrown>),
}

impl Actor {
    pub(super) fn publish(self, sim: &mobs::Simulation, chunks: &Chunks) -> io::Result<()> {
        match self {
            Self::Stand(stand) => sim.publish_dispensed_stand(*stand),
            Self::Egg(mob) => sim.publish_dispensed_mob(chunks, *mob)?,
            Self::Vehicle(vehicle) => sim.publish_vehicle(*vehicle),
            Self::Projectile(shot) => sim.publish_dispensed_shot(*shot),
        }
        Ok(())
    }
}

pub(in crate::play::world) fn supported(item: &Item, registry: &RegistrySnapshot) -> bool {
    registered_behavior(item) || equipment::can_dispense(item, registry)
}

fn registered_behavior(item: &Item) -> bool {
    item.is_shulker_box()
        || Boat::dispense_kind(item).is_some()
        || Thrown::dispense_sound(&item.id).is_some()
        || item.id == STAND
        || item.id == SKULL
        || egg_kind(item).is_some()
        || item.fish_kind().is_some()
        || matches!(
            item.id.as_str(),
            WATER
                | LAVA
                | SNOW
                | EMPTY
                | MEAL
                | WAX
                | FUEL
                | GLASS
                | POTION
                | SHEARS
                | BRUSH
                | PUMPKIN
                | TNT
                | FLINT
        )
}

pub(in crate::play::world) struct Device<'a> {
    pub pos: Pos,
    pub face: usize,
    pub source: &'a Arc<ChunkData>,
    pub slots: &'a [Option<Item>],
    pub slot: usize,
}

pub(in crate::play::world) enum Outcome {
    Handled,
    Retry,
    Fallback(u8),
}

enum Use {
    // An unfillable empty bucket calls super.execute. An unplaceable
    // full bucket calls DefaultDispenseItemBehavior.dispense, which also
    // runs its own sound and smoke before the outer behavior repeats them.
    Fallback(u8),
    Fertilize,
    DispenseTnt,
    IgniteTnt,
    Light,
    Vehicle(&'static str, crate::auxiliary::EntityPose, Option<Arc<str>>),
    Projectile([f64; 3]),
    Spawn(Option<crate::mobs::Kind>),
    Construct,
    Skull(Box<Batch>),
    PlaceBox,
    Wax(copper::Copper),
    Change(BlockState),
    FillBottle,
    Harvest,
    ShearEntities,
    Failed,
    Evaporate,
    Replace {
        new: BlockState,
        remainder: &'static str,
        sound: Option<&'static str>,
        destroy: bool,
    },
}

// BucketPickup and LiquidBlockContainer facts were exported directly
// from block states in the same table used by the player's BucketItem.
fn action(sim: &mobs::Simulation, old: &BlockState, stack: &Item) -> Option<Use> {
    // MobBucketItem contains the same flowing water as a normal bucket.
    // Keep the original stack for both BlockDispenseEvent and the spawn.
    let item = if stack.fish_kind().is_some() {
        WATER
    } else {
        stack.id.as_str()
    };
    if Item::shulker_box_id(item) {
        return Some(Use::PlaceBox);
    }
    match item {
        MEAL => return Some(Use::Fertilize),
        TNT => {
            return Some(if sim.clock.rules().tnt_explodes {
                Use::DispenseTnt
            } else {
                Use::Failed
            });
        }
        FLINT if *old.name() == TNT => {
            return Some(if sim.clock.rules().tnt_explodes {
                Use::IgniteTnt
            } else {
                Use::Failed
            });
        }
        FLINT => return Some(Use::Light),
        PUMPKIN => {
            return Some(if sim.registry.is_air(old) {
                Use::Construct
            } else {
                Use::Failed
            });
        }
        WAX => {
            return Some(
                copper::Copper::from_state(old)
                    .filter(|metal| !metal.waxed)
                    .map_or(Use::Fallback(1), Use::Wax),
            );
        }
        FUEL if *old.name() == "minecraft:respawn_anchor" => {
            return Some(anchor::charged(old).map_or(Use::Failed, Use::Change));
        }
        FUEL => return Some(Use::Fallback(1)),
        GLASS | SHEARS
            if (*old.name() == "minecraft:beehive" || *old.name() == "minecraft:bee_nest")
                && old.property("honey_level").is_some_and(|v| *v == "5") =>
        {
            return Some(Use::Harvest);
        }
        SHEARS => return Some(Use::ShearEntities),
        GLASS => {
            return Some(
                if crate::fluids::containers::submerged(&sim.registry, Some(old)).ok()? {
                    Use::FillBottle
                } else {
                    Use::Fallback(1)
                },
            );
        }
        // The dispenser checks the same dirt tag as player use, without
        // the player's restriction against clicking the bottom face.
        POTION => {
            return Some(if water_to_mud(old, stack) {
                Use::Change(BlockState::new("minecraft:mud"))
            } else {
                Use::Fallback(2)
            });
        }
        _ => (),
    }
    let registry = &sim.registry;
    let id = registry.block_id(old)?;
    let state = registry.block_state(id)?;
    let meta = registry.block_metadata(id)?;
    let props = sim.targeting.as_ref()?.bucket_properties(id)?;
    let air = BlockState::new("minecraft:air");
    let logged = |wet| {
        let state = old
            .expanded_state(registry)
            .unwrap_or_else(|| old.clone())
            .with_property("waterlogged", if wet { "true" } else { "false" });
        if wet
            && (cake::candle(&state.name().to_string_lossy()) || crate::chunk::Campfire::block(old))
        {
            state.with_property("lit", "false")
        } else {
            state
        }
    };
    if item == EMPTY {
        if !props.pickup {
            return Some(Use::Fallback(1));
        }
        let (new, remainder) = match state.name.as_str() {
            "minecraft:water" | "minecraft:lava" if state.pairs().any(|p| p == ("level", "0")) => (
                air,
                if state.name == "minecraft:water" {
                    WATER
                } else {
                    LAVA
                },
            ),
            super::bubble::COLUMN => (air, WATER),
            "minecraft:powder_snow" => (air, SNOW),
            _ if props.simple_waterlogged
                && state.pairs().any(|p| p == ("waterlogged", "true")) =>
            {
                (logged(false), WATER)
            }
            _ => return Some(Use::Fallback(1)),
        };
        return Some(Use::Replace {
            new,
            remainder,
            sound: None,
            destroy: false,
        });
    }
    let replace = match item {
        SNOW => false,
        WATER => props.replace_water || props.accepts_water,
        LAVA => props.replace_lava,
        _ => return None,
    };
    if !meta.is_air && !replace {
        return Some(Use::Fallback(2));
    }
    if item == WATER && sim.dimension.water_evaporates() {
        return Some(Use::Evaporate);
    }
    let inside = item == WATER && props.accepts_water && props.container;
    if meta.has_block_entity && !inside {
        return Some(Use::Fallback(2));
    }
    let (new, sound) = if inside {
        if !props.simple_waterlogged {
            return None;
        }
        (logged(true), "minecraft:item.bucket.empty")
    } else if item == SNOW {
        (
            BlockState::new("minecraft:powder_snow"),
            "minecraft:item.bucket.empty_powder_snow",
        )
    } else {
        let water = item == WATER;
        (
            BlockState::new(if water {
                "minecraft:water"
            } else {
                "minecraft:lava"
            })
            .with_property("level", "0"),
            if water {
                "minecraft:item.bucket.empty"
            } else {
                "minecraft:item.bucket.empty_lava"
            },
        )
    };
    Some(Use::Replace {
        new,
        remainder: EMPTY,
        sound: Some(sound),
        destroy: !inside && !meta.is_air && !props.liquid,
    })
}

impl Patch<'_> {
    fn set_bucket_state(&mut self, pos @ [x, y, z]: Pos, new: BlockState) -> io::Result<bool> {
        let Some(old) = self.block(pos) else {
            return Ok(false);
        };
        if old.name() != new.name()
            || !self
                .registry
                .chunk_metadata(&old)
                .is_some_and(|m| m.has_block_entity)
        {
            return self.set(pos, new);
        }
        let key = cell(pos);
        if self.writing.contains(&key)
            || !self.sim.dimension.build_range().contains(&y)
            || !self
                .registry
                .chunk_metadata(&new)
                .is_some_and(|m| m.has_block_entity)
        {
            return Ok(false);
        }
        let data = Arc::make_mut(self.terrain.get_mut(&key).unwrap());
        // A waterlogged state keeps the existing block entity in the column.
        data.set_block(x, y, z, new.clone())
            .map_err(io::Error::other)?;
        self.batch.edits.push(Edit {
            pos,
            old,
            new,
            revision: data.block_revision(),
            fire_delay: None,
            thawed: false,
        });
        Ok(true)
    }
}

impl Device<'_> {
    fn effects(&self, chunks: &Chunks, success: bool) {
        let item = self.slots[self.slot].as_ref().unwrap();
        self.effects_for(chunks, success, item);
    }

    fn effects_for(&self, chunks: &Chunks, success: bool, item: &Item) {
        let effects = &chunks[&cell(self.pos)].effects;
        let event = if success {
            Thrown::dispense_sound(&item.id).unwrap_or(1000)
        } else {
            1001
        };
        effects.level_event(self.pos, event);
        effects.level_event_data(self.pos, 2000, self.face as u32);
    }

    fn place_box(
        &self,
        sim: &mobs::Simulation,
        chunks: &Chunks,
        live: &Arc<TickWorld>,
        old: &BlockState,
        item: &Item,
    ) -> io::Result<Option<Batch>> {
        let pos @ [x, y, z] = offset(self.pos, self.face);
        let key = cell(pos);
        let registry = &sim.registry;
        let Some(meta) = registry.chunk_metadata(old) else {
            return Ok(None);
        };
        let replaceable = if *old.name() == "minecraft:snow" {
            old.property("layers").is_none_or(|n| *n == "1")
        } else {
            meta.is_air || meta.replaceable
        };
        if !replaceable || meta.has_block_entity || !sim.dimension.build_range().contains(&y) {
            return Ok(None);
        }
        let mut data = chunks[&key].chunk.read().unwrap().clone();
        // DirectionalPlaceContext clicks upward when the block below the
        // target is non-air. Otherwise it uses the dispenser's own facing.
        let unsupported = !sim.dimension.build_range().contains(&(y - 1))
            || data
                .block(x, y - 1, z)
                .and_then(|s| registry.chunk_metadata(s))
                .is_some_and(|m| m.is_air);
        let face = if unsupported { self.face } else { 1 };
        let state = BlockState::new(item.id.as_str()).with_property(
            "facing",
            ["down", "up", "north", "south", "west", "east"][face],
        );
        if !registry
            .chunk_metadata(&state)
            .is_some_and(|m| m.has_block_entity)
        {
            return Ok(None);
        }
        let min = pos.map(f64::from);
        let area = crate::registry::CollisionBox {
            min,
            max: min.map(|v| v + 1.),
        };
        let buildable = !sim.blocks_building(key, area);
        let approved = if let Some(callback) = &sim.dispense_events {
            matches!(
                callback(DispenseEvent {
                    owner: live.clone(),
                    chunk: data.clone(),
                    pos: self.pos,
                    action: DispenseAction::CanBuild {
                        pos,
                        state: state.clone(),
                        buildable
                    },
                }),
                DispenseReply::Allow
            )
        } else {
            buildable
        };
        if !approved || !Arc::ptr_eq(&chunks[&key].chunk.read().unwrap(), &data) {
            return Ok(None);
        }
        let column = Arc::make_mut(&mut data);
        let previous = column
            .set_block(x, y, z, state.clone())
            .map_err(io::Error::other)?;
        if shulker::place_item(column, pos, &state, item, registry).is_err() {
            return Ok(None);
        }
        let mut batch = Batch::default();
        batch.notify_neighbors.push(0);
        batch.edits.push(Edit {
            pos,
            old: previous,
            new: state,
            revision: column.block_revision(),
            fire_delay: None,
            thawed: false,
        });
        batch.updated.insert(key, data);
        Ok(Some(batch))
    }

    pub(in crate::play::world) fn run(
        &self,
        farm: Scheduled<'_>,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        power: &circuit::Simulation,
        live: &Arc<TickWorld>,
    ) -> io::Result<Outcome> {
        let stack = self.slots[self.slot].as_ref().unwrap();
        self.run_stack(farm, chunks, ground, power, live, stack, 0)
    }

    #[allow(clippy::too_many_arguments)]
    fn run_stack(
        &self,
        farm: Scheduled<'_>,
        chunks: &mut Chunks,
        ground: &ground::Ground,
        power: &circuit::Simulation,
        live: &Arc<TickWorld>,
        stack: &Item,
        chain_depth: u8,
    ) -> io::Result<Outcome> {
        let Scheduled { sim, flow } = farm;
        let in_place_java = ground.in_place_java;
        let unavailable = |loaded: &crate::play::world::Loaded| {
            (loaded.copied && !in_place_java)
                || !loaded.editable
                || loaded.writing.strong_count() != 0
        };
        let at @ [x, y, z] = offset(self.pos, self.face);
        let target = chunks[&cell(at)].chunk.read().unwrap().clone();
        let old = match target.block(x, y, z).cloned() {
            Some(state) => state,
            None if stack.id == SHEARS => BlockState::new("minecraft:air"),
            None => return Ok(Outcome::Fallback(1)),
        };
        if stack.id == BRUSH {
            return self.brush(sim, chunks, ground, power, live, stack, chain_depth != 0);
        }
        if equipment::can_dispense(stack, &sim.registry)
            && (!registered_behavior(stack)
                || matches!(stack.id.as_str(), PUMPKIN | SKULL) && !sim.registry.is_air(&old))
        {
            return self.equip(
                Scheduled { sim, flow },
                chunks,
                ground,
                power,
                live,
                stack,
                chain_depth,
            );
        }
        let mut use_item = if stack.id == SKULL {
            let mut patch = Patch::new(sim, chunks, ground);
            if !golem::wither::dispense(&mut patch, at, self.face)? {
                return self.equip(
                    Scheduled { sim, flow },
                    chunks,
                    ground,
                    power,
                    live,
                    stack,
                    chain_depth,
                );
            }
            Use::Skull(Box::new(patch.finish(chunks)?))
        } else if Thrown::dispense_sound(&stack.id).is_some() {
            Use::Projectile(DIRECTIONS[self.face].map(f64::from))
        } else if stack.id == STAND {
            Use::Spawn(None)
        } else if let Some(kind) = egg_kind(stack) {
            Use::Spawn(Some(kind))
        } else if let Some(kind) = Boat::dispense_kind(stack) {
            let data = chunks[&cell(at)].chunk.read().unwrap();
            let Some(pose) = Boat::dispense_pose(
                &sim.registry,
                kind,
                self.pos,
                self.face,
                &old,
                data.block(x, y - 1, z),
            )?
            else {
                return Ok(Outcome::Fallback(2));
            };
            let Ok(name) = Boat::item_name(stack) else {
                return Ok(Outcome::Handled);
            };
            if sim.registry.id("minecraft:entity_type", kind).is_none() {
                return Ok(Outcome::Handled);
            }
            Use::Vehicle(kind, pose, name)
        } else {
            let Some(action) = action(sim, &old, stack) else {
                return Ok(Outcome::Fallback(1));
            };
            action
        };
        if let Use::Fallback(n) = use_item {
            return Ok(Outcome::Fallback(n));
        }
        let light = if matches!(use_item, Use::Light) {
            let patch = Patch::new(sim, chunks, ground);
            let Some(light) = fire::light::Light::from_dispenser(&patch, self.pos, self.face, live)
            else {
                self.effects(chunks, false);
                return Ok(Outcome::Handled);
            };
            Some((patch, light))
        } else {
            None
        };
        // A dispenser only places a carved pumpkin above an eligible base.
        // Use a private head to verify the complete pattern before firing.
        let pumpkin = if matches!(use_item, Use::Construct) {
            let mut patch = Patch::new(sim, chunks, ground);
            let state = BlockState::new(PUMPKIN).with_property("facing", "north");
            if !patch.set(at, state)? {
                self.effects(chunks, false);
                return Ok(Outcome::Handled);
            }
            let Some(blocks) =
                golem::find(&patch, at).filter(|b| b[if b.len() == 9 { 3 } else { 0 }] == at)
            else {
                return self.equip(
                    Scheduled { sim, flow },
                    chunks,
                    ground,
                    power,
                    live,
                    stack,
                    chain_depth,
                );
            };
            if blocks.iter().any(|&p| !live.owns(cell(p))) {
                return Ok(Outcome::Handled);
            }
            if blocks.iter().any(|&p| patch.writing.contains(&cell(p))) {
                return Ok(Outcome::Retry);
            }
            patch.batch.notify_neighbors.push(0);
            Some((patch, blocks))
        } else {
            None
        };
        let mut tnt_origin = [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5];
        // A fully charged anchor neither ejects glowstone nor dispatches
        // a target event. PreDispense has already observed the selection.
        if let Some(callback) = &sim.dispense_events
            && !matches!(use_item, Use::Failed)
        {
            let mut one = stack.clone();
            if one.id != SHEARS {
                one.count = 1;
            }
            let event = DispenseEvent {
                pos: self.pos,
                chunk: self.source.clone(),
                owner: live.clone(),
                action: if let Use::Vehicle(_, pose, _) = &use_item {
                    DispenseAction::PlaceVehicle {
                        item: one.clone(),
                        position: pose.pos,
                    }
                } else if let Use::Projectile(velocity) = &use_item {
                    DispenseAction::Dispense {
                        item: one.clone(),
                        velocity: *velocity,
                    }
                } else if one.id == SHEARS || matches!(use_item, Use::Spawn(_)) {
                    DispenseAction::Dispense {
                        item: one.clone(),
                        velocity: [0.; 3],
                    }
                } else {
                    DispenseAction::Target {
                        item: one.clone(),
                        pos: at,
                    }
                },
            };
            match callback(event) {
                DispenseReply::Allow => (),
                DispenseReply::Replace { item, velocity } if item == one && item.id == TNT => {
                    tnt_origin = velocity;
                }
                DispenseReply::Replace { item, velocity } if item == one => {
                    if let Use::Vehicle(_, pose, _) = &mut use_item {
                        pose.pos = velocity;
                    } else if let Use::Projectile(direction) = &mut use_item {
                        *direction = velocity;
                    }
                }
                DispenseReply::Replace { item, .. }
                    if matches!(one.id.as_str(), WATER | LAVA | SNOW)
                        && matches!(item.id.as_str(), WATER | LAVA | SNOW)
                        && item.count == 1
                        && !item.has_components() =>
                {
                    let Some(replacement) = action(sim, &old, &item) else {
                        return Ok(Outcome::Handled);
                    };
                    use_item = replacement;
                }
                _ => {
                    self.effects(
                        chunks,
                        matches!(stack.id.as_str(), WATER | LAVA | SNOW | EMPTY | POTION)
                            || stack.fish_kind().is_some()
                            || matches!(
                                use_item,
                                Use::Projectile(_) | Use::Vehicle(..) | Use::Spawn(_)
                            ),
                    );
                    return Ok(Outcome::Handled);
                }
            }
        }
        let mut batch = Batch::default();
        let mut sound = None;
        let mut evaporating = false;
        let mut same_block = false;
        let mut extinguished = None;
        let mut light_event = None;
        let mut remainder = None;
        let mut shear_entities = matches!(use_item, Use::ShearEntities);
        match use_item {
            // A replacement that cannot be emptied falls back to ejecting
            // the originally selected stack.
            Use::Fallback(n) => return Ok(Outcome::Fallback(n)),
            Use::Failed => {
                self.effects(chunks, false);
                return Ok(Outcome::Handled);
            }
            Use::DispenseTnt => {
                let target = tnt_origin.map(|v| v.floor() as i32);
                if !tnt_origin.into_iter().all(f64::is_finite)
                    || !sim.dimension.build_range().contains(&target[1])
                    || !live.owns(cell(target))
                    || chunks.get(&cell(target)).is_none_or(unavailable)
                {
                    self.effects(chunks, false);
                    return Ok(Outcome::Handled);
                }
                batch.tnt.push(sim.dispensed_tnt(tnt_origin)?);
            }
            Use::Spawn(egg) => {
                let approved = |action, chunk| {
                    sim.dispense_events.as_ref().is_none_or(|callback| {
                        matches!(
                            callback(DispenseEvent {
                                pos: self.pos,
                                chunk,
                                owner: live.clone(),
                                action,
                            }),
                            DispenseReply::Allow
                        )
                    })
                };
                let target = chunks[&cell(at)].chunk.read().unwrap().clone();
                if !approved(
                    DispenseAction::PreSpawn {
                        pos: at,
                        kind: egg.map_or(STAND, crate::mobs::Kind::id),
                    },
                    target.clone(),
                ) {
                    self.effects_for(chunks, true, stack);
                    return Ok(Outcome::Handled);
                }
                let actor = if let Some(kind) = egg {
                    let Some(mob) = sim.dispensed_egg(chunks, live, at, self.face, kind, stack)?
                    else {
                        self.effects_for(chunks, true, stack);
                        return Ok(Outcome::Handled);
                    };
                    Actor::Egg(Box::new(mob))
                } else {
                    let Some(stand) = sim.dispensed_stand(at, self.face, stack)? else {
                        self.effects_for(chunks, true, stack);
                        return Ok(Outcome::Handled);
                    };
                    if !approved(
                        DispenseAction::ArmorStand {
                            entity: stand.id,
                            uuid: stand.uuid,
                            pose: stand.pose,
                            appearance: stand.appearance,
                            name: stand.name.clone(),
                        },
                        self.source.clone(),
                    ) {
                        self.effects_for(chunks, true, stack);
                        return Ok(Outcome::Handled);
                    }
                    Actor::Stand(Box::new(stand))
                };
                if !Arc::ptr_eq(&target, &chunks[&cell(at)].chunk.read().unwrap()) {
                    return Ok(Outcome::Handled);
                }
                batch.dispensed = Some(actor);
            }
            Use::Projectile(direction) => {
                let Some(mut shot) =
                    sim.dispense_shot(self.pos, self.face, direction, stack.clone())?
                else {
                    return Ok(Outcome::Handled);
                };
                let key = shot.pose.chunk();
                if !live.owns(key) || chunks.get(&key).is_none_or(unavailable) {
                    return Ok(Outcome::Retry);
                }
                // ProjectileDispenseBehavior shrinks the stack after the
                // spawn attempt even if ProjectileLaunchEvent vetoes it.
                if sim.dispense_events.as_ref().is_none_or(|callback| {
                    match callback(DispenseEvent {
                        pos: self.pos,
                        chunk: self.source.clone(),
                        owner: live.clone(),
                        action: DispenseAction::Launch {
                            item: shot.item.clone(),
                            entity: shot.id,
                            uuid: shot.uuid,
                            pose: shot.pose,
                        },
                    }) {
                        DispenseReply::Allow => true,
                        DispenseReply::Launch(edit) => shot.apply_launch(edit),
                        _ => false,
                    }
                }) {
                    batch.dispensed = Some(Actor::Projectile(Box::new(shot)));
                }
            }
            Use::Vehicle(kind, pose, name) => {
                if pose.validate().is_err()
                    || !sim
                        .dimension
                        .build_range()
                        .contains(&(pose.pos[1].floor() as i32))
                    || !live.owns(pose.chunk())
                    || chunks.get(&pose.chunk()).is_none_or(unavailable)
                {
                    self.effects_for(chunks, true, stack);
                    return Ok(Outcome::Handled);
                }
                let mut vehicle = sim.prepare_vehicle(kind, pose)?;
                vehicle.name = name;
                batch.dispensed = Some(Actor::Vehicle(Box::new(vehicle)));
            }
            Use::IgniteTnt => {
                let mut patch = Patch::new(sim, chunks, ground);
                let data = &patch.terrain[&cell(at)];
                if !data.bed_space(at)
                    || sim
                        .tnt_event(data, at, crate::play::TntAction::Dispenser(self.pos))
                        .is_none()
                    || !patch.set(at, BlockState::new("minecraft:air"))?
                {
                    self.effects(chunks, false);
                    return Ok(Outcome::Handled);
                }
                patch.batch.tnt.push(sim.new_tnt(at, None, false)?);
                patch.batch.primed.push(at);
                patch.batch.notify_neighbors.push(0);
                batch = patch.finish(chunks)?;
            }
            Use::Light => {
                let (mut patch, light) = light.expect("validated dispenser ignition");
                light_event = light.apply(&mut patch, chunks, self.pos, at, live)?;
                batch = patch.finish(chunks)?;
            }
            Use::Construct => {
                let (mut patch, blocks) = pumpkin.expect("validated pumpkin pattern");
                golem::stage(&mut patch, blocks)?;
                batch = patch.finish(chunks)?;
            }
            Use::Skull(placement) => batch = *placement,
            Use::Wax(metal) => {
                let mut patch = Patch::new(sim, chunks, ground);
                if !metal.apply(&mut patch, at, &old, metal.state(&old, metal.stage, true))? {
                    self.effects(chunks, false);
                    return Ok(Outcome::Handled);
                }
                patch.batch.events.push((at, 3003, 0));
                batch = patch.finish(chunks)?;
                sound = Some("minecraft:item.honeycomb.wax_on");
            }
            Use::Change(new) => {
                let mut patch = Patch::new(sim, chunks, ground);
                if !patch.set(at, new)? {
                    self.effects(chunks, false);
                    return Ok(Outcome::Handled);
                }
                patch.batch.notify_neighbors.push(0);
                batch = patch.finish(chunks)?;
                if stack.id == POTION {
                    remainder = Some(Item::new(GLASS, 1)?);
                } else {
                    sound = Some("minecraft:block.respawn_anchor.charge");
                }
            }
            Use::Harvest => {
                let mut patch = Patch::new(sim, chunks, ground);
                let drops = if stack.id == SHEARS {
                    sound = Some("minecraft:block.beehive.shear");
                    vec![Item::new("honeycomb", 3)?]
                } else {
                    remainder = Some(Item::new("honey_bottle", 1)?);
                    Vec::new()
                };
                if patch.take_honey(at, &old, None, drops)? {
                    if stack.id == SHEARS {
                        patch.batch.shearing.push((at, None));
                    }
                    batch = patch.finish(chunks)?;
                } else if stack.id == SHEARS {
                    shear_entities = true;
                    sound = None;
                } else {
                    self.effects(chunks, false);
                    return Ok(Outcome::Handled);
                }
            }
            Use::ShearEntities => (),
            Use::FillBottle => {
                remainder = Some(crate::fluids::containers::water_bottle(&sim.registry)?);
            }
            Use::PlaceBox => {
                let Some(placement) = self.place_box(sim, chunks, live, &old, stack)? else {
                    self.effects(chunks, false);
                    return Ok(Outcome::Handled);
                };
                batch = placement;
            }
            Use::Fertilize => {
                let mut patch = Patch::new(sim, chunks, ground);
                if !patch.bone_meal(at, &old)? && !aquatic::spread(&mut patch, at, None)? {
                    self.effects(chunks, false);
                    return Ok(Outcome::Handled);
                }
                for pos in patch.batch.happy.drain(..) {
                    effects::happy(&sim.players, &sim.registry, pos);
                }
                effects::level(&sim.players, at, 1505, 15);
                // Unlike player use, the dispenser already spent the meal
                // when the listener sees the captured growth.
                if patch.approve_meal(chunks, at, None)? {
                    batch = patch.finish(chunks)?;
                }
            }
            Use::Evaporate => {
                evaporating = true;
                remainder = Some(Item::new(EMPTY, 1)?);
            }
            Use::Replace {
                new,
                remainder: result,
                sound: cue,
                destroy,
            } => {
                if !Arc::ptr_eq(&chunks[&cell(at)].chunk.read().unwrap(), &target)
                    || flow.is_none() && result != SNOW && *new.name() != "minecraft:powder_snow"
                {
                    return Ok(Outcome::Handled);
                }
                let mut patch = Patch::new(sim, chunks, ground);
                if destroy {
                    let Some(id) = sim.registry.block_id(&old) else {
                        return Ok(Outcome::Handled);
                    };
                    if sim.clock.rules().block_drops {
                        let Some(tables) = sim.loot.as_ref() else {
                            return Ok(Outcome::Handled);
                        };
                        let Some((drops, _)) = tables.destroyed(
                            &sim.registry,
                            &old,
                            &mut reward_random()?,
                            &mut reward_random()?,
                        ) else {
                            return Ok(Outcome::Handled);
                        };
                        patch
                            .drops
                            .extend(drops.into_iter().map(|s| (ground::Source::Block(at), s)));
                    }
                    patch.batch.events.push((at, 2001, id));
                }
                same_block = old.name() == new.name();
                extinguished = liquid::waterlogging_sound(&old, &new);
                if patch.set_bucket_state(at, new.clone())? {
                    patch.batch.notify_neighbors.push(0);
                } else if sim.registry.block_id(&old) != sim.registry.block_id(&new) {
                    return Ok(Outcome::Handled);
                }
                batch = patch.finish(chunks)?;
                remainder = Some(Item::new(result, 1)?);
                sound = cue;
            }
        }

        let mut slots = self.slots.to_vec();
        if chain_depth == 0 {
            let selected = slots[self.slot].as_mut().unwrap();
            if selected.id == SHEARS || selected.id == FLINT {
                let limit = crate::menu::metadata(&sim.registry, selected)?.max_damage;
                let damage = precipitation::with_level_random(|rng| {
                    if selected.id == SHEARS {
                        crate::enchantments::tool_wear_with_registry(
                            selected,
                            1,
                            &sim.registry,
                            rng,
                        )
                    } else {
                        Ok(crate::enchantments::tool_wear(selected, 1, rng))
                    }
                })?;
                let next = selected.damage().saturating_add(damage);
                if damage != 0 {
                    if next >= limit {
                        if selected.id == SHEARS && selected.count > 1 {
                            selected.count -= 1;
                            selected.set_damage(0)?;
                        } else {
                            slots[self.slot] = None;
                        }
                    } else {
                        selected.set_damage(next)?;
                    }
                }
            } else {
                selected.count -= 1;
                if selected.count == 0 {
                    slots[self.slot] = None;
                }
            }
        }
        let mut overflow = false;
        if let Some(result) = remainder.filter(|_| chain_depth == 0 || stack.count > 1) {
            // DispenserBlockEntity.insertItem visits slots in order. An
            // earlier empty slot wins over a later matching honey stack.
            let max = crate::drops::stack_limit(&result, &sim.registry)?;
            if chain_depth == 0 && slots[self.slot].is_none() {
                slots[self.slot] = Some(result);
            } else if let Some(into) = slots.iter_mut().find(|s| {
                s.as_ref().is_none_or(|i| {
                    i.id == result.id && i.components() == result.components() && i.count < max
                })
            }) {
                if let Some(existing) = into {
                    existing.count += 1;
                } else {
                    *into = Some(result);
                }
            } else {
                let (start, velocity) = motion(self.pos, self.face)?;
                let mut drops = ground.prepare(chunks, ground::Source::Mob(start), vec![result])?;
                drops[0].dispensed(velocity);
                batch.items.extend(drops);
                overflow = true;
            }
        }
        let key = cell(self.pos);
        if !Arc::ptr_eq(&chunks[&key].chunk.read().unwrap(), self.source) {
            return Ok(Outcome::Handled);
        }
        // Unbreaking can absorb all tool wear. Still publish the authorized
        // block and entity effects without rewriting an unchanged inventory.
        let changed = slots != self.slots;
        if changed {
            let data = batch
                .updated
                .entry(key)
                .or_insert_with(|| self.source.clone());
            if !StorageGrid::DISPENSER.write(
                Arc::make_mut(data),
                self.pos,
                &slots,
                &sim.registry,
            )? {
                return Ok(Outcome::Handled);
            }
        }
        if batch
            .updated
            .keys()
            .any(|k| !live.owns(*k) || chunks.get(k).is_none_or(unavailable))
        {
            return Ok(Outcome::Handled);
        }
        if !batch.items.is_empty() && !ground.dispense(std::mem::take(&mut batch.items)) {
            return Ok(Outcome::Retry);
        }
        if stack.id == POTION {
            // The five splashes and bottle sound originate at the dispenser.
            effects::mud_splash(sim, &chunks[&key], self.pos)?;
        }
        let sheared = if shear_entities {
            let Some(sheared) = sim.dispense_shears(chunks, ground, self.pos, at, stack, || {
                Arc::ptr_eq(&chunks[&key].chunk.read().unwrap(), self.source)
            })?
            else {
                self.effects(chunks, false);
                return Ok(Outcome::Handled);
            };
            Some(sheared)
        } else {
            None
        };
        batch.publish(sim, chunks, ground, flow, Some(power))?;
        if let Some(sheared) = sheared {
            ground.publish(sheared.drops);
            power.game_event(chunks, sheared.origin, "minecraft:shear", None);
        }
        if let Some(cue) = extinguished {
            liquid::waterlogging_feedback(chunks, power, &sim.registry, at, cue);
        }
        if changed {
            chunks.get_mut(&key).unwrap().container_changed(self.pos);
        }
        if stack.id == SKULL {
            power.game_event(
                chunks,
                at.map(|v| f64::from(v) + 0.5),
                "minecraft:block_place",
                None,
            );
            golem::wither::construct(sim, chunks, ground, flow, at)?;
        } else if let Some(event) = light_event {
            power.game_event(chunks, at.map(|v| f64::from(v) + 0.5), event, None);
        } else if egg_kind(stack).is_some() {
            power.game_event(
                chunks,
                self.pos.map(|v| f64::from(v) + 0.5),
                "minecraft:entity_place",
                None,
            );
        }
        if same_block && let Some(flow) = flow {
            // The general publication notifies on block type changes.
            // Waterlogging also changes fluid without changing the type.
            flow.notify(chunks, ground, at)?;
        }
        let feedback = &chunks[&cell(at)].effects;
        if stack.id == TNT {
            sim.play_tnt(chunks, tnt_origin);
            power.game_event(
                chunks,
                tnt_origin.map(|v| v.floor() + 0.5),
                "minecraft:entity_place",
                None,
            );
        } else if stack.is_shulker_box() {
            if let Some(id) = sim
                .registry
                .id("minecraft:sound_event", "minecraft:block.stone.place")
            {
                feedback.block_sound(at, id, 1., 0.8, None);
            }
        } else if evaporating {
            if let Some(id) = sim
                .registry
                .id("minecraft:sound_event", "minecraft:block.fire.extinguish")
            {
                let pitch = precipitation::with_level_random(|rng| {
                    Ok(2.6 + (rng.next_float() - rng.next_float()) * 0.8)
                })?;
                feedback.block_sound(at, id, 0.5, pitch, None);
            }
            if let Some(id) = sim
                .registry
                .id("minecraft:particle_type", "minecraft:large_smoke")
            {
                sim.players
                    .broadcast(at.map(f64::from), 32., evaporation::smoke(id, at));
            }
        } else if stack.fish_kind().is_none()
            && let Some(id) = sound.and_then(|s| sim.registry.id("minecraft:sound_event", s))
        {
            feedback.block_sound(at, id, 1., 1., None);
        }
        // checkExtraContent follows successful emptying even when water
        // evaporated. A fallback ejection or veto returned before this point.
        if stack.fish_kind().is_some() {
            sim.release_fish(chunks, live, at, stack, None, evaporating)?;
        }
        if overflow {
            self.effects_for(chunks, true, stack);
        }
        self.effects_for(chunks, true, stack);
        Ok(Outcome::Handled)
    }
}
