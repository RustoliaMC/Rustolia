use super::*;
use crate::redstone::{self, Kind};
use world::farming::can_replace_block;

mod anchor;
mod bookshelf;
mod cake;
mod campfire;
mod chains;
mod composter;
mod crystals;
pub(super) mod debug_stick;
mod eggs;
mod eyes;
mod farming;
mod flower_pot;
mod hive;
mod ignite;
mod jukebox;
mod lectern;
mod placing;
mod pot;
#[cfg(test)]
mod replacement_tests;
mod shaped;
mod signs;
mod special;
mod stairs;
mod statue;
mod strip;
mod vault;
mod wooden_shelf;

pub(super) const FACES: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

pub(super) use crate::protocol::pack_position as pack;
use crate::protocol::unpack_position as unpack;

struct Interaction {
    pos: [i32; 3],
    hit: [f64; 3],
    inside: bool,
    action: Action,
    sequence: u32,
}

enum Action {
    Swap,
    Release,
    Stab,
    Drop(bool),
    Break,
    Abort,
    Stop,
    Place(u32, usize),
    Ignored,
}

impl Player {
    fn placeable(
        &self,
        session: &Session<'_>,
        pos: [i32; 3],
        item: &Item,
        face: usize,
        replace_clicked: bool,
        target: &BlockState,
    ) -> Option<BlockState> {
        let registry = session.registry;
        let wet = || placing::wet(registry, target);
        // Only a placement against a support promotes its face in the
        // nearest-direction search. Axis and hit rules still use the hit face.
        let support_face = if replace_clicked {
            redstone::placement::nearest(self.pose.rotation)[0] ^ 1
        } else {
            face
        };
        let kind = redstone::kind(&item.id);
        if crate::chunk::Campfire::named(&item.id) {
            let wet = wet();
            let [x, y, z] = pos;
            let hay = session
                .view
                .block([x, y - 1, z])
                .is_some_and(|s| *s.name() == "minecraft:hay_block");
            let dir = (self.pose.rotation[0] / 90. + 0.5).floor() as i32 & 3;
            let state = BlockState::new(item.id.as_str())
                .with_property("facing", ["south", "west", "north", "east"][dir as usize])
                .with_property("waterlogged", if wet { "true" } else { "false" })
                .with_property("signal_fire", if hay { "true" } else { "false" })
                .with_property("lit", if wet { "false" } else { "true" });
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.id == "minecraft:tnt" {
            return (!session.world.copied() || session.world.in_place_java())
                .then(|| BlockState::new("minecraft:tnt").with_property("unstable", "false"));
        }
        if item.id == world::farming::turtle::EGGS {
            return (!session.world.copied() || session.world.in_place_java()).then(|| {
                BlockState::new(item.id.as_str())
                    .with_property("eggs", "1")
                    .with_property("hatch", "0")
            });
        }
        if item.id == world::flower_pot::EMPTY {
            // FlowerPotBlock inherits BlockBehaviour.canSurvive.
            return Some(BlockState::new(world::flower_pot::EMPTY));
        }
        if (session.world.copied() && !session.world.in_place_java())
            && (placing::handles(&item.id)
                || item.id == "minecraft:redstone"
                || item.id == crate::chunk::HOPPER
                || item.id == crate::chunk::LECTERN
                || item.id == crate::chunk::SHELF
                || item.id == crate::chunk::pot::ID
                || item.id == "minecraft:end_portal_frame"
                || item.id == "minecraft:respawn_anchor"
                || matches!(
                    item.id.as_str(),
                    "minecraft:carved_pumpkin" | "minecraft:jack_o_lantern"
                )
                || matches!(
                    kind,
                    Kind::Lever
                        | Kind::Bell
                        | Kind::Button(_)
                        | Kind::Plate(_)
                        | Kind::Sensor
                        | Kind::Target
                        | Kind::Lamp
                        | Kind::Bulb
                        | Kind::Torch
                        | Kind::Repeater
                        | Kind::Comparator
                        | Kind::Observer
                ))
        {
            return None;
        }
        if placing::handles(&item.id) {
            return placing::placement(
                session,
                item,
                pos,
                face,
                self.pose.rotation,
                replace_clicked,
                wet(),
            );
        }
        // Item use, cooldown and stack limits stay on the held stack.
        // Only reject components that would require unsupported block data.
        let block_data = item
            .components()
            .iter()
            .any(|(key, _)| !crate::consumption::custom::use_only(&key.to_string_lossy()));
        if (item.id == crate::chunk::LECTERN && block_data)
            || (item.id == crate::chunk::SHELF
                && item.components().iter().any(|(key, _)| {
                    *key != Item::CONTAINER
                        && !crate::consumption::custom::use_only(&key.to_string_lossy())
                }))
        {
            return None;
        }
        if item.id == crate::hopper::compost::ID {
            if block_data {
                return None;
            }
            let state = crate::hopper::compost::state(0);
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.id == crate::chunk::JUKEBOX {
            if block_data {
                return None;
            }
            let state = BlockState::new(crate::chunk::JUKEBOX).with_property("has_record", "false");
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.id == crate::chunk::BEACON {
            return ((!block_data || item.custom_name().is_some())
                && (!session.world.copied() || session.world.in_place_java()))
            .then(|| BlockState::new(crate::chunk::BEACON));
        }
        if item.id == crate::chunk::CONDUIT
            && !block_data
            && (!session.world.copied() || session.world.in_place_java())
        {
            let fluid = registry.fluid_state(registry.chunk_metadata(target)?.fluid_state)?;
            let wet = fluid.name == "minecraft:water"
                || fluid.name == "minecraft:flowing_water"
                    && fluid.pairs().any(|(k, v)| k == "level" && v == "8");
            return Some(
                BlockState::new(crate::chunk::CONDUIT)
                    .with_property("waterlogged", if wet { "true" } else { "false" }),
            );
        }
        if item.id == world::farming::DRIED_GHAST {
            if (session.world.copied() && !session.world.in_place_java()) || block_data {
                return None;
            }
            let heading = ((self.pose.rotation[0] / 90. + 0.5).floor() as i32 & 3) as usize;
            let state = BlockState::new(item.id.as_str())
                .with_property("facing", ["north", "east", "south", "west"][heading])
                .with_property("hydration", "0")
                .with_property("waterlogged", wet().to_string());
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.id == crate::chunk::heart::ID {
            if (session.world.copied() && !session.world.in_place_java()) || block_data {
                return None;
            }
            let axis = ["y", "y", "z", "z", "x", "x"].get(face)?;
            let state = BlockState::new(item.id.as_str())
                .with_property("creaking_heart_state", "uprooted")
                .with_property("axis", *axis)
                .with_property("natural", "false");
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.id == crate::chunk::catalyst::ID {
            if (session.world.copied() && !session.world.in_place_java()) || block_data {
                return None;
            }
            let state = BlockState::new(item.id.as_str()).with_property("bloom", "false");
            registry.block_id(&state)?;
            return Some(state);
        }
        if kind == Kind::Sensor && !block_data {
            let water = wet();
            let mut state = BlockState::new(item.id.as_str())
                .with_property("waterlogged", if water { "true" } else { "false" })
                .with_property("sculk_sensor_phase", "inactive")
                .with_property("power", "0");
            if item.id == "minecraft:calibrated_sculk_sensor" {
                let facing = (self.pose.rotation[0] / 90. + 0.5).floor() as i32 & 3;
                state = state.with_property(
                    "facing",
                    ["south", "west", "north", "east"][facing as usize],
                );
            }
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.id == crate::chunk::pot::ID {
            let dir = (self.pose.rotation[0] / 90. + 0.5).floor() as i32 & 3;
            let water = wet();
            let state = BlockState::new(crate::chunk::pot::ID)
                .with_property("facing", ["south", "west", "north", "east"][dir as usize])
                .with_property("waterlogged", if water { "true" } else { "false" })
                .with_property("cracked", "false");
            registry.block_id(&state)?;
            return Some(state);
        }
        if kind == Kind::Bell && !block_data {
            return redstone::bell::placement(registry, pos, face, self.pose.rotation[0], |p| {
                registry.block_id(&session.view.block(p)?)
            });
        }
        if kind == Kind::Repeater {
            return Some(redstone::placement::repeater(self.pose.rotation[0]));
        }
        if kind == Kind::Comparator {
            return Some(redstone::placement::comparator(self.pose.rotation[0]));
        }
        if kind == Kind::Observer {
            return Some(redstone::placement::observer(self.pose.rotation));
        }
        if kind == Kind::Torch {
            let state = redstone::placement::torch(pos, support_face, self.pose.rotation, |p| {
                session
                    .view
                    .block(p)
                    .and_then(|s| registry.chunk_metadata(&s))
                    .map_or((0, 0), |s| (s.sturdy_faces, s.center_support_faces))
            })?;
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.id == "minecraft:redstone"
            || matches!(
                kind,
                Kind::Target | Kind::Lamp | Kind::Bulb | Kind::Plate(_)
            )
        {
            let name = if item.id == "minecraft:redstone" {
                "minecraft:redstone_wire"
            } else {
                &item.id
            };
            let state = registry.block_state(registry.default_block_state(name)?)?;
            return Some(
                state
                    .pairs()
                    .fold(BlockState::new(name), |s, (k, v)| s.with_property(k, v)),
            );
        }
        if matches!(kind, Kind::Lever | Kind::Button(_)) {
            let state = redstone::placement::control(
                &item.id,
                pos,
                support_face,
                self.pose.rotation,
                |p| {
                    session
                        .view
                        .block(p)
                        .and_then(|s| registry.chunk_metadata(&s))
                        .map_or(0, |s| s.sturdy_faces)
                },
            )?;
            registry.block_id(&state)?;
            return Some(state);
        }
        if crate::chunk::statue::named(&item.id)
            && (!session.world.copied() || session.world.in_place_java())
        {
            let heading = (self.pose.rotation[0] * 4. / 360. + 0.5).floor() as i32 & 3;
            let wet = wet();
            let state = BlockState::new(item.id.as_str())
                .with_property(
                    "facing",
                    ["north", "east", "south", "west"][heading as usize],
                )
                .with_property("waterlogged", if wet { "true" } else { "false" })
                .with_property(crate::chunk::statue::POSE, item.statue_pose().ok()?);
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.is_hive() {
            let heading = (self.pose.rotation[0] * 4. / 360. + 0.5).floor() as i32 & 3;
            let state = BlockState::new(item.id.as_str())
                .with_property(
                    "facing",
                    ["north", "east", "south", "west"][heading as usize],
                )
                .with_property("honey_level", item.honey_level().ok()?.to_string().as_str());
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.id == "minecraft:grindstone" {
            let heading = (self.pose.rotation[0] * 4. / 360. + 0.5).floor() as i32 & 3;
            let (attachment, facing) = if face < 2 {
                (
                    if face == 1 { "floor" } else { "ceiling" },
                    ["south", "west", "north", "east"][heading as usize],
                )
            } else {
                ("wall", ["north", "south", "west", "east"][face - 2])
            };
            let state = BlockState::new(item.id.as_str())
                .with_property("face", attachment)
                .with_property("facing", facing);
            registry.block_id(&state)?;
            return Some(state);
        }
        if crate::anvil::is_anvil(&item.id) {
            let heading = (self.pose.rotation[0] * 4. / 360. + 0.5).floor() as i32 & 3;
            let facing = ["west", "north", "east", "south"][heading as usize];
            let state = BlockState::new(item.id.as_str()).with_property("facing", facing);
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.custom_name().is_some() && item.id == "minecraft:ender_chest" {
            return None;
        }
        if let Some(bed) = crate::chunk::Bed::placement(&item.id, pos, self.pose.rotation[0]) {
            if block_data
                || session.spawn_protected(bed.head)
                || !session
                    .view
                    .block(bed.head)
                    .is_some_and(|s| can_replace_block(registry, &s, &item.id))
            {
                return None;
            }
            let [foot, _] = bed.states();
            registry.block_id(&foot)?;
            return Some(foot);
        }
        if item.id == "minecraft:chest" {
            let state = crate::chunk::ChestPair::placement(
                pos,
                self.pose.rotation[0],
                FACES[face],
                self.motion.shift,
                wet(),
                |p| session.view.block(p),
            );
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.id == crate::chunk::HOPPER {
            let facing = ["down", "down", "south", "north", "east", "west"][face];
            let state = BlockState::new(crate::chunk::HOPPER)
                .with_property("facing", facing)
                .with_property("enabled", "true");
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.id == "minecraft:barrel" {
            let state = BlockState::new("minecraft:barrel")
                .with_property("facing", crate::physics::barrel_facing(self.pose.rotation))
                .with_property("open", "false");
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.id == crate::brewing::STAND {
            let stand = BlockState::new(crate::brewing::STAND)
                .with_property("has_bottle_0", "false")
                .with_property("has_bottle_1", "false")
                .with_property("has_bottle_2", "false");
            registry.block_id(&stand)?;
            return Some(stand);
        }
        if item.id == "minecraft:trial_spawner" {
            let state = BlockState::new("minecraft:trial_spawner")
                .with_property("ominous", "false")
                .with_property("trial_spawner_state", "inactive");
            registry.block_id(&state)?;
            return Some(state);
        }
        if item.id == crate::chunk::vault::ID {
            // VaultBlock faces the player, like a furnace.
            let heading = (self.pose.rotation[0] * 4. / 360. + 0.5).floor() as i32 & 3;
            let facing = ["north", "east", "south", "west"][heading as usize];
            let state = BlockState::new(crate::chunk::vault::ID)
                .with_property("facing", facing)
                .with_property("ominous", "false")
                .with_property("vault_state", "inactive");
            registry.block_id(&state)?;
            return Some(state);
        }
        if matches!(
            item.id.as_str(),
            "minecraft:enchanting_table" | "minecraft:cauldron" | "minecraft:spawner"
        ) {
            let state = BlockState::new(item.id.as_str());
            registry.block_id(&state)?;
            return Some(state);
        }
        if matches!(
            item.id.as_str(),
            "minecraft:end_portal_frame"
                | "minecraft:carved_pumpkin"
                | "minecraft:jack_o_lantern"
                | "minecraft:ender_chest"
                | "minecraft:stonecutter"
                | "minecraft:loom"
                | crate::chunk::LECTERN
                | crate::chunk::SHELF
        ) || crate::furnace::FurnaceKind::from_block(&item.id).is_some()
        {
            let heading = (self.pose.rotation[0] * 4. / 360. + 0.5).floor() as i32 & 3;
            let facing = ["north", "east", "south", "west"][heading as usize];
            let oriented = BlockState::new(item.id.as_str()).with_property("facing", facing);
            let state = if item.id == "minecraft:end_portal_frame" {
                oriented.with_property("eye", "false")
            } else if item.id == "minecraft:ender_chest" {
                oriented.with_property("waterlogged", wet().to_string())
            } else if item.id == crate::chunk::SHELF {
                crate::chunk::Shelf::default().state(facing)
            } else if item.id == crate::chunk::LECTERN {
                oriented
                    .with_property("has_book", "false")
                    .with_property("powered", "false")
            } else if matches!(
                item.id.as_str(),
                "minecraft:stonecutter"
                    | "minecraft:loom"
                    | "minecraft:carved_pumpkin"
                    | "minecraft:jack_o_lantern"
            ) {
                oriented
            } else {
                oriented.with_property("lit", "false")
            };
            registry.block_id(&state)?;
            return Some(state);
        }
        let id = registry.placement_state(registry.id("minecraft:item", &item.id)?)?;
        let meta = registry.block_metadata(id)?;
        if !meta.full_collision || meta.has_block_entity || meta.has_fluid || meta.dynamic_shape {
            return None;
        }
        let state = registry.block_state(id)?;
        let mut placed = BlockState::new(state.name.clone());
        for (key, value) in state.pairs() {
            let value = match key {
                "axis" => ["y", "z", "x"][face / 2],
                "snowy" => value,
                "charges" if item.id == "minecraft:respawn_anchor" => "0",
                _ => return None,
            };
            placed = placed.with_property(key, value);
        }
        registry.block_id(&placed)?;
        Some(placed)
    }

    pub(super) fn in_reach(&self, pos: [i32; 3]) -> bool {
        self.within_range(pos, 1.)
    }

    pub(super) fn block_range(&self) -> f64 {
        let default = if self.abilities.mode == GameMode::Creative {
            5.
        } else {
            4.5
        };
        self.command_value(crate::attributes::Key::BlockRange, default)
    }

    pub(super) fn within_range(&self, pos: [i32; 3], buffer: f64) -> bool {
        let [x, y, z] = self.pose.pos;
        let range = buffer + self.block_range();
        let distance = [x, y + self.geometry().eye(), z]
            .into_iter()
            .zip(pos)
            .map(|(eye, cell)| {
                let min = f64::from(cell);
                (eye - eye.clamp(min, min + 1.)).powi(2)
            })
            .sum::<f64>();
        distance < range * range
    }

    fn place(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        hand: u32,
        face: usize,
        hit: [f64; 3],
    ) -> io::Result<bool> {
        self.place_hit(session, pos, hand, face, hit, false)
    }

    fn place_hit(
        &mut self,
        session: &mut Session<'_>,
        pos: [i32; 3],
        hand: u32,
        face: usize,
        hit: [f64; 3],
        inside: bool,
    ) -> io::Result<bool> {
        let index = if hand == 0 { self.selected } else { 40 };
        let Some(item) = self.inventory[index].as_ref().filter(|item| item.count > 0) else {
            return Ok(false);
        };
        // PlaceOnWaterBlockItem.useOn passes. Its use() receives a second
        // packet and clips a fresh source-fluid ray from the player's eye.
        if world::farming::lily::item(&item.id) {
            return Ok(false);
        }
        let against = std::array::from_fn(|i| pos[i] - FACES[face][i]);
        if item.id == debug_stick::ID {
            let Some(state) = session.view.block(against) else {
                return Ok(false);
            };
            if self.use_debug_stick(session, against, state, index, true)? {
                self.swing_interaction(session, hand == 1, true)?;
                return Ok(true);
            }
            return Ok(false);
        }
        if world::Cushion::color(&item.id).is_some() {
            let mut eye = self.pose.pos;
            eye[1] += self.geometry().eye();
            if self.dead()
                || self.has_transient_items()
                || self.menus.active.id() != 0
                || !session.world.place_cushion(
                    &session.view,
                    session.slot,
                    world::CushionPlacement {
                        clicked: against,
                        face: face as u8,
                        hit,
                        eye,
                        yaw: self.pose.rotation[0],
                        hand: hand as u8,
                        stack: item.clone(),
                    },
                )?
            {
                self.force_held_slot(session, index)?;
                return Ok(false);
            }
            self.finish_placement(session, index, true)?;
            self.swing_interaction(session, hand == 1, true)?;
            return Ok(true);
        }
        if item.id == "minecraft:armor_stand" {
            if self.dead() || self.has_transient_items() || self.menus.active.id() != 0 {
                self.force_held_slot(session, index)?;
                return Ok(false);
            }
            match session.world.use_stand(
                &session.view,
                session.slot,
                hand as u8,
                Some(item),
                world::StandAction::Place {
                    clicked: against,
                    face: face as u8,
                    yaw: self.pose.rotation[0],
                },
            )? {
                world::StandReply::Handled => {}
                world::StandReply::Cancelled => {
                    self.sync_contents(session)?;
                    return Ok(false);
                }
                _ => {
                    self.force_held_slot(session, index)?;
                    return Ok(false);
                }
            }
            self.finish_placement(session, index, true)?;
            self.swing_interaction(session, hand == 1, true)?;
            return Ok(true);
        }
        if matches!(
            item.id.as_str(),
            "minecraft:item_frame" | "minecraft:glow_item_frame" | "minecraft:painting"
        ) {
            if self.dead()
                || self.has_transient_items()
                || self.menus.active.id() != 0
                || crate::menu::metadata(session.registry, item).is_err()
            {
                self.force_held_slot(session, index)?;
                return Ok(false);
            }
            let result = if item.id == "minecraft:painting" {
                session.world.place_painting(
                    &session.view,
                    session.slot,
                    pos,
                    face as u8,
                    item.clone(),
                    hand,
                )?
            } else {
                session.world.place_frame(
                    &session.view,
                    session.slot,
                    pos,
                    face as u8,
                    item.clone(),
                    hand,
                )?
            };
            match result {
                world::FrameResult::Placed => {}
                world::FrameResult::Cancelled => {
                    self.sync_contents(session)?;
                    return Ok(false);
                }
                _ => {
                    self.force_held_slot(session, index)?;
                    return Ok(false);
                }
            }
            self.finish_placement(session, index, true)?;
            self.swing_interaction(session, hand == 1, true)?;
            return Ok(true);
        }
        if item.id == "minecraft:brush" {
            return self.begin_brush(session, hand);
        }
        if let Some(kind) = farming::item(&item.id) {
            return self.use_farm_item(session, against, hand, face, kind);
        }
        if matches!(
            item.id.as_str(),
            "minecraft:flint_and_steel" | "minecraft:fire_charge"
        ) {
            return self.use_igniter(session, against, hand, face);
        }
        if item.id == crate::crafting::fireworks::ROCKET {
            let origin = std::array::from_fn(|i| {
                f64::from(against[i]) + hit[i] + 0.15 * f64::from(FACES[face][i])
            });
            return self.launch_rocket(session, index, Some(origin));
        }
        if item.id.ends_with("_spawn_egg") {
            return self.use_spawn_egg(session, against, hand, face);
        }
        let snow_bucket = item.id == "minecraft:powder_snow_bucket";
        let sculk = item.id == crate::play::world::SHRIEKER;
        let spawner = item.id == "minecraft:spawner";
        let trial = matches!(
            item.id.as_str(),
            "minecraft:trial_spawner" | crate::chunk::vault::ID
        );
        let sign = crate::chunk::Sign::entity_id(&item.id).is_some();
        let banner = crate::player_data::is_banner(&item.id);
        let pot = item.id == crate::chunk::pot::ID;
        let conduit = item.id == crate::chunk::CONDUIT;
        let sensor = redstone::kind(&item.id) == Kind::Sensor;
        let door = redstone::kind(&item.id) == Kind::Door;
        let spike = item.id == crate::play::world::farming::pointed::ID;
        let turtle_egg = item.id == world::farming::turtle::EGGS;
        let shulker = item.is_shulker_box();
        let hive = item.is_hive();
        let statue = crate::chunk::statue::named(&item.id);
        let named_storage = crate::chunk::ChestPair::named_variant(&item.id)
            || ((matches!(item.id.as_str(), "minecraft:chest" | "minecraft:barrel")
                || crate::chunk::ChunkData::nameable_machine(&item.id))
                && item.custom_name().is_some())
            || crate::chunk::StorageGrid::dispenser_item(&item.id);
        // The owner validates block-entity creation and multi-block placement.
        let check_placement_on_copy = sign
            || door
            || snow_bucket
            || item.id == crate::chunk::JUKEBOX
            || crate::chunk::Campfire::named(&item.id)
            || item.id == crate::hopper::compost::ID;
        let special = check_placement_on_copy
            || sculk
            || item.id == world::farming::DRIED_GHAST
            || item.id == crate::chunk::heart::ID
            || item.has_container()
            || matches!(
                redstone::kind(&item.id),
                Kind::Note | Kind::Daylight | Kind::Skull | Kind::WoodenShelf
            )
            || item.id == crate::chunk::BEACON
            || item.id == crate::chunk::CRAFTER
            || item.id == redstone::sulfur::ID
            || conduit
            || spawner
            || trial
            || sensor
            || banner
            || pot
            || spike
            || turtle_egg
            || shulker
            || hive
            || statue
            || named_storage;
        if special
            && (((session.world.copied() && !session.world.in_place_java())
                && !check_placement_on_copy)
                || self.dead()
                || self.has_transient_items()
                || (!shulker
                    && !hive
                    && !statue
                    && !banner
                    && !pot
                    && !named_storage
                    && item.components().iter().any(|(key, _)| {
                        let name = key.to_string_lossy();
                        *key != Item::CONTAINER
                            && !crate::consumption::custom::use_only(&name)
                            && !(redstone::kind(&item.id) == Kind::Skull
                                && matches!(
                                    name.as_str(),
                                    Item::PROFILE | Item::NOTE_SOUND | crate::anvil::CUSTOM_NAME
                                ))
                    }))
                || crate::menu::metadata(session.registry, item).is_err())
        {
            self.force_held_slot(session, index)?;
            return Ok(false);
        }
        let shaped = sign || banner || shaped::supports(&item.id);
        let scaffold = item.id == world::farming::scaffold::ID;
        let (pos, target, state) = if scaffold {
            if !self.in_reach(against) || session.world.copied() && !session.world.in_place_java() {
                return Ok(false);
            }
            match placing::scaffold_placement(
                session,
                against,
                face,
                self.pose.rotation[0],
                self.motion.shift,
                inside,
            ) {
                Ok(placement) => placement,
                Err(placing::ScaffoldFailure::Blocked) => return Ok(false),
                Err(placing::ScaffoldFailure::TooHigh(limit)) => {
                    session.build_warning("build.tooHigh", crate::nbt::Tag::Int(limit))?;
                    return Ok(false);
                }
            }
        } else if shaped {
            if self.dead() || self.has_transient_items() {
                return Ok(false);
            }
            let Some(placement) = shaped::placement(
                session,
                &item.id,
                against,
                face,
                hit,
                self.pose.rotation,
                self.motion.shift,
            ) else {
                if special {
                    self.force_held_slot(session, index)?;
                }
                return Ok(false);
            };
            placement
        } else {
            let Some((pos, target)) =
                placing::target(session, against, pos, &item.id, self.motion.shift)
            else {
                return Ok(false);
            };
            let state = if turtle_egg && *target.name() == world::farming::turtle::EGGS {
                let count = world::farming::turtle::count(&target) + 1;
                target.clone().with_property("eggs", count.to_string())
            } else {
                let Some(state) = self.placeable(session, pos, item, face, pos == against, &target)
                else {
                    return Ok(false);
                };
                state
            };
            (pos, target, state)
        };
        // Scaffold traversal can extend far beyond the reachable click.
        if !scaffold && !self.in_reach(pos) {
            return Ok(false);
        }
        // CraftEventFactory.canBuild also checks the placed block. A click
        // outside the protected square can target a neighbor inside it.
        if session.spawn_protected(pos) {
            self.send_slot(session.conn, session.registry, index)?;
            return Ok(false);
        }
        let Some(shapes) = World::placement_shapes(session.registry, pos, &state) else {
            return Ok(false);
        };
        // Include this connection's latest pose even before the roster refresh.
        let intersects = |body| shapes.iter().any(|(_, shape)| shape.intersects(&body));
        if intersects(self.geometry().body(self.pose.pos))
            || session.slot.others().values().any(|peer| {
                peer.mode != GameMode::Spectator
                    && peer.pose.is_some_and(|(pose, _)| {
                        intersects(peer.metadata.geometry().body(pose.pos))
                    })
            })
        {
            return Ok(false);
        }
        let place = BlockPlacement {
            door: door.then(|| (self.pose.rotation[0], shaped::door_hit(hit, against, pos))),
            against,
            hand,
            item: item.clone(),
        };
        if !session.world.compare_and_set(
            &session.view,
            pos,
            target,
            state,
            session.slot,
            events::Action::Place(place),
        )? {
            if special {
                self.force_held_slot(session, index)?;
            } else if shaped {
                self.send_slot(session.conn, session.registry, index)?;
            }
            return Ok(false);
        }
        // setPlacedBy plays a second, non-predicted cue at the actual cell.
        if item.id == world::farming::DRIED_GHAST
            && let Some(placed) = session.view.block(pos)
            && *placed.name() == world::farming::DRIED_GHAST
        {
            let key = if placed.property("waterlogged").is_some_and(|v| *v == "true") {
                "minecraft:block.dried_ghast.place_in_water"
            } else {
                "minecraft:block.dried_ghast.place"
            };
            if let Some(sound) = session.registry.id("minecraft:sound_event", key) {
                session.world.effects.block_sound(pos, sound, 1., 1., None);
            }
        }
        if let Some(placed) = session.view.block(pos)
            && let Some(profile) = session.world.block_sounds(session.registry, &placed)
        {
            let sound = if snow_bucket {
                session
                    .registry
                    .id(
                        "minecraft:sound_event",
                        "minecraft:item.bucket.empty_powder_snow",
                    )
                    .unwrap_or(profile.place)
            } else {
                profile.place
            };
            session.world.effects.block_sound(
                against,
                sound,
                (profile.volume + 1.) * 0.5,
                profile.pitch * 0.8,
                Some(session.slot.id),
            );
        }
        let original = item.clone();
        self.swing_interaction(session, hand == 1, true)?;
        if self.abilities.mode == GameMode::Survival {
            if snow_bucket {
                self.stats
                    .increment(session, statistics::USED, &original.id, 1);
                return self.exchange_container(
                    session,
                    index,
                    Some(Item::new("minecraft:bucket", 1)?),
                );
            }
            let stack = self.inventory[index].as_mut().unwrap();
            stack.count -= 1;
            if stack.count == 0 {
                self.inventory[index] = None;
            }
        }
        self.complete_block_action(session, index, &original)?;
        if let Some(state) = session.view.block(pos) {
            let name = state.name().to_string_lossy();
            let key = if name == world::farming::DRIED_GHAST
                && state.property("waterlogged").is_some_and(|v| *v == "true")
            {
                "minecraft:dried_ghast[waterlogged=true]"
            } else {
                &name
            };
            self.advance_with_item(session, &original, |tool| {
                crate::triggers::TriggerEvent::PlacedBlock { pos, tool }
            })?;
            self.advance_event(session, crate::advancements::Event::Place, key)?;
        }
        if self.abilities.mode == GameMode::Survival {
            session.flush()?;
            self.send_slot(session.conn, session.registry, index)?;
        } else if sign || banner || pot {
            session.flush()?;
        }
        if sign {
            // ItemStack.useOn opens newly placed blank signs on the front.
            self.open_sign_editor(session, pos, true)?;
        }
        Ok(true)
    }

    fn decode_action(&self, id: u32, mut data: &[u8]) -> io::Result<Interaction> {
        let action = varint(&mut data, 5)?;
        let mut pos = unpack(i64::from_be_bytes(read(&mut data)?));
        let mut inside = false;
        let mut hit = [0.; 3];
        let action = if id == 41 {
            let [face] = read::<1>(&mut data)?;
            match action {
                0 if face < 6 => Action::Break,
                2 => Action::Abort,
                3 => Action::Stop,
                4 | 5 => Action::Drop(action == 4),
                6 => Action::Release,
                7 => Action::Swap,
                8 => Action::Stab,
                _ => Action::Ignored,
            }
        } else {
            let face = varint(&mut data, 5)? as usize;
            let delta = FACES
                .get(face)
                .ok_or_else(|| invalid("unknown block face"))?;
            for (i, (axis, offset)) in pos.iter_mut().zip(delta).enumerate() {
                let fraction = f32::from_be_bytes(read(&mut data)?);
                if !fraction.is_finite() {
                    return Err(invalid("bad hit location"));
                }
                hit[i] = f64::from(fraction);
                *axis += offset;
            }
            let [inside_flag, _border_flag] = read::<2>(&mut data)?;
            inside = inside_flag != 0;
            Action::Place(action, face)
        };
        let sequence = varint(&mut data, 5)?;
        end(data)?;
        Ok(Interaction {
            pos,
            hit,
            inside,
            action,
            sequence,
        })
    }

    pub(super) fn interact(
        &mut self,
        id: u32,
        data: &[u8],
        session: &mut Session<'_>,
    ) -> io::Result<()> {
        let Interaction {
            pos,
            hit,
            inside,
            action,
            sequence,
        } = self.decode_action(id, data)?;
        if !self.client_load.ready() {
            return Ok(());
        }
        let negative_sequence = sequence > i32::MAX as u32;
        let bad_hit = hit.iter().any(|axis| !(-1.0..=2.0).contains(axis));
        if negative_sequence || bad_hit {
            session.packet_diagnostics.rejected(
                PacketOutcome::Resync,
                if bad_hit {
                    "block hit outside range"
                } else {
                    "negative block sequence"
                },
            );
            let held = match action {
                Action::Place(hand, face) => {
                    session.correct(std::array::from_fn(|i| pos[i] - FACES[face][i]))?;
                    if hand == 1 { 40 } else { self.selected }
                }
                _ => self.selected,
            };
            session.correct(pos)?;
            self.force_held_slot(session, held)?;
            if !negative_sequence {
                let mut ack = Vec::new();
                put_varint(&mut ack, sequence as usize);
                session.conn.send(4, &ack)?;
            }
            return Ok(());
        }
        if let Action::Drop(whole) = action {
            return self.throw_selected(session, whole);
        }
        if matches!(action, Action::Release) {
            return self.release_item(session);
        }
        if matches!(action, Action::Swap) {
            return self.swap_hands(session);
        }
        if matches!(action, Action::Stab) {
            if !self.waiting && self.abilities.mode != GameMode::Spectator {
                self.stab_swing(session)?;
            }
            return Ok(());
        }
        let allowed = !self.waiting && self.abilities.mode.may_build();
        // UseItemOn validates the clicked block before resolving placement.
        let clicked = match action {
            Action::Place(hand, face) if hand <= 1 => {
                let against = std::array::from_fn(|i| pos[i] - FACES[face][i]);
                self.in_reach(against).then_some(against)
            }
            _ => None,
        };
        let access = clicked.map(|against| {
            let passthrough = session
                .world
                .environment
                .allow_using_signs_inside_spawn_protection
                && session.view.block(against).is_some_and(|state| {
                    crate::chunk::Sign::entity_id(&state.name().to_string_lossy()).is_some()
                });
            if passthrough {
                BlockInteraction::Allowed
            } else {
                session.block_interaction(against)
            }
        });
        let handled = match action {
            Action::Abort => {
                self.abort_mining(session, pos)?;
                true
            }
            Action::Break if allowed && self.in_reach(pos) => self.start_mining(session, pos)?,
            Action::Stop if allowed && self.in_reach(pos) => self.stop_mining(session, pos)?,
            Action::Place(hand, _)
                if !self.waiting
                    && let Some(against) = clicked
                    && access == Some(BlockInteraction::SpawnProtected) =>
            {
                session.send_spawn_protection(against)?;
                let index = if hand == 0 { self.selected } else { 40 };
                self.send_slot(session.conn, session.registry, index)?;
                false
            }
            Action::Place(hand, face)
                if !self.waiting
                    && access == Some(BlockInteraction::Allowed)
                    && let Some(against) = clicked =>
            {
                let target = session.view.block(against);
                if target.is_some() {
                    // CraftBukkit stops active use before dispatching useItemOn,
                    // even when the block will consume the interaction itself.
                    self.cancel_use(session)?;
                }
                let name = target
                    .as_ref()
                    .map(|b| b.name().to_string_lossy())
                    .unwrap_or_default();
                let suppress = self.abilities.mode != GameMode::Spectator
                    && self.motion.shift
                    && (self.inventory[self.selected].is_some() || self.inventory[40].is_some());
                let held = if hand == 0 { self.selected } else { 40 };
                let eye = name == "minecraft:end_portal_frame"
                    && self.inventory[held]
                        .as_ref()
                        .is_some_and(|item| item.id == "minecraft:ender_eye");
                let crystal = matches!(name.as_str(), "minecraft:obsidian" | "minecraft:bedrock")
                    && self.inventory[held]
                        .as_ref()
                        .is_some_and(|item| item.id == "minecraft:end_crystal");
                let cart = self.inventory[held]
                    .as_ref()
                    .and_then(|item| world::Boat::cart_item(&item.id))
                    .filter(|_| redstone::rail::rail(&name));
                let map_banner = crate::chunk::Banner::dye_name(&name).is_some()
                    && self.inventory[held]
                        .as_ref()
                        .is_some_and(|item| item.is_map());
                let fence = name.ends_with("_fence") && self.abilities.mode != GameMode::Spectator;
                let carve = name == "minecraft:pumpkin"
                    && self.inventory[held]
                        .as_ref()
                        .is_some_and(|s| s.id == "minecraft:shears");
                let statue = crate::chunk::statue::named(&name);
                let harvest = crate::chunk::Hive::is_hive(&name)
                    && self.inventory[held].as_ref().is_some_and(|i| {
                        matches!(i.id.as_str(), "minecraft:glass_bottle" | "minecraft:shears")
                    });
                let interact_item = self.inventory[held].as_ref().is_some_and(|s| {
                    matches!(
                        s.id.as_str(),
                        "minecraft:brush"
                            | "minecraft:painting"
                            | "minecraft:item_frame"
                            | "minecraft:glow_item_frame"
                    ) || world::Cushion::color(&s.id).is_some()
                });
                let usable = self.inventory[held].as_ref().is_some_and(|item| {
                    Self::has_item_action(session, item) || item.id == debug_stick::ID
                });
                let block_item = self.inventory[held]
                    .as_ref()
                    .filter(|item| item.count > 0)
                    .and_then(|item| session.registry.id("minecraft:item", &item.id))
                    .and_then(|id| session.registry.placement_state(id))
                    .is_some();
                let on_cooldown = self.inventory[held]
                    .as_ref()
                    .is_some_and(|item| self.on_item_cooldown(item));
                self.life.clicked_item = None;
                let decision = if eye
                    || usable
                    || (allowed && block_item)
                    || on_cooldown
                    || world::farming::cake::block(&name)
                    || crate::chunk::Bed::is_pair(&name)
                    || interact_item
                    || world::flower_pot::is_pot(&name)
                    || crate::chunk::WoodenShelf::named(&name)
                    || name == crate::chunk::JUKEBOX
                    || crate::chunk::Campfire::named(&name)
                    || name == "minecraft:tnt"
                    || name == crate::hopper::compost::ID
                    || cart.is_some()
                    || harvest
                    || statue
                    || carve
                    || name == "minecraft:bell"
                    || name == crate::chunk::vault::ID
                    || fence
                    || map_banner
                    || crystal
                    || matches!(
                        name.as_str(),
                        crate::chunk::SHELF | crate::chunk::pot::ID | "minecraft:respawn_anchor"
                    ) {
                    session.world.interact_block(
                        &session.view,
                        session.slot,
                        events::BlockClick {
                            pos: against,
                            face,
                            hand,
                            hit,
                            item: self.inventory[held].clone(),
                            usable: usable || on_cooldown,
                            item_only: false,
                            spectator: self.abilities.mode == GameMode::Spectator,
                            on_cooldown,
                        },
                    )?
                } else {
                    events::BlockUse {
                        deny_item: on_cooldown,
                        ..events::BlockUse::default()
                    }
                };
                if usable && let Some(item) = &self.inventory[held] {
                    self.life.clicked_item = Some(eating::ClickedItem {
                        pos: against,
                        hand,
                        item: item.clone(),
                        denied: decision.deny_item,
                    });
                }
                let handled = if decision.deny_block {
                    if name == world::farming::cake::CAKE {
                        self.life.sent = None;
                        self.sync_health(session)?;
                    }
                    if block_item && allowed && !decision.deny_item {
                        let placed = self.place_hit(session, pos, hand, face, hit, inside)?;
                        if !placed {
                            self.force_held_slot(session, held)?;
                        }
                        placed
                    } else {
                        self.force_held_slot(session, held)?;
                        true
                    }
                } else if statue
                    && !suppress
                    && self.abilities.mode != GameMode::Spectator
                    && let Some(state) = target.as_ref()
                    && self.use_statue(session, against, state, hand, decision.deny_item)?
                {
                    true
                } else if fence
                    && ((hand == 0 && !suppress)
                        || (allowed
                            && !decision.deny_item
                            && self.inventory[held]
                                .as_ref()
                                .is_some_and(|s| s.id == "minecraft:lead")))
                    && session
                        .world
                        .use_knot(
                            &session.view,
                            session.slot,
                            hand == 1,
                            world::KnotAction::Bind(against),
                        )?
                        .is_some()
                {
                    // FenceBlock.useWithoutItem and LeadItem.useOn both move
                    // an existing link and do not consume another lead.
                    session.flush_effects(false)?;
                    self.swing_interaction(session, hand == 1, false)?;
                    true
                } else if cart.is_some() {
                    let item = self.inventory[held].as_ref().unwrap();
                    if !allowed
                        || decision.deny_item
                        || self.dead()
                        || self.has_transient_items()
                        || crate::menu::metadata(session.registry, item).is_err()
                        || !session.world.place_cart(
                            &session.view,
                            session.slot,
                            against,
                            target.as_ref().unwrap().clone(),
                            item,
                            hand,
                            face,
                        )?
                    {
                        self.force_held_slot(session, held)?;
                        false
                    } else {
                        self.finish_placement(session, held, true)?;
                        self.swing_interaction(session, hand == 1, true)?;
                        true
                    }
                } else if map_banner {
                    allowed && !decision.deny_item && self.use_map_banner(session, against, held)?
                } else if crystal && let Some(base) = target.as_ref() {
                    if !allowed || decision.deny_item {
                        self.force_held_slot(session, held)?;
                        false
                    } else {
                        self.use_end_crystal(session, against, base, hand, face)?
                    }
                } else if eye && let Some(frame) = target.as_ref() {
                    if !allowed || decision.deny_item {
                        self.force_held_slot(session, held)?;
                        false
                    } else {
                        self.use_eye(session, against, frame, hand)?
                    }
                } else if allowed
                    && !decision.deny_item
                    && let Some(clicked) = target.as_ref()
                    && self.strip_log(session, against, clicked, hand)?
                {
                    true
                } else if suppress {
                    allowed
                        && !decision.deny_item
                        && self.place_hit(session, pos, hand, face, hit, inside)?
                } else if hand == 0
                    && crate::chunk::WoodenShelf::named(&name)
                    && self.abilities.mode != GameMode::Spectator
                    && let Some(state) = target.as_ref()
                    && self.use_wooden_shelf(session, against, state, face, hit)?
                {
                    true
                } else if crate::chunk::Campfire::named(&name)
                    && self.abilities.mode != GameMode::Spectator
                    && let Some(state) = target.as_ref()
                    && self.interact_campfire(session, against, state, hand)?
                {
                    true
                } else if world::farming::cake::block(&name)
                    && self.abilities.mode != GameMode::Spectator
                    && let Some(state) = target.as_ref()
                    && self.use_cake(session, against, state, hand, hit[1])?
                {
                    true
                } else if world::flower_pot::is_pot(&name)
                    && let Some(state) = target.as_ref()
                {
                    self.abilities.mode == GameMode::Spectator
                        || self.use_flower_pot(session, against, state, hand)?
                        || (allowed
                            && !decision.deny_item
                            && self.place_hit(session, pos, hand, face, hit, inside)?)
                } else if name == crate::chunk::vault::ID
                    && self.abilities.mode != GameMode::Spectator
                    && self.inventory[held].is_some()
                    && let Some(state) = target.as_ref()
                    && state
                        .property("vault_state")
                        .is_some_and(|s| *s == "active")
                {
                    self.try_vault_key(session, against, state, hand)?
                } else if hand == 0
                    && name == "minecraft:bell"
                    && self.abilities.mode != GameMode::Spectator
                    && session
                        .world
                        .use_bell(&session.view, session.slot, against, face, hit[1])?
                {
                    self.swing_interaction(session, false, true)?;
                    true
                } else if carve && self.abilities.mode != GameMode::Spectator {
                    self.carve_pumpkin(session, against, hand, face)?
                } else if harvest
                    && self.abilities.mode != GameMode::Spectator
                    && let Some(state) = target.as_ref()
                    && state.property("honey_level").is_some_and(|v| *v == "5")
                {
                    self.harvest_hive(session, against, state, hand)?
                } else if matches!(
                    name.as_str(),
                    crate::chunk::SHELF
                        | crate::chunk::JUKEBOX
                        | crate::hopper::compost::ID
                        | crate::chunk::pot::ID
                        | "minecraft:respawn_anchor"
                ) && let Some(state) = target.as_ref()
                {
                    let used = if self.abilities.mode == GameMode::Spectator {
                        true
                    } else if name == crate::chunk::JUKEBOX {
                        self.use_jukebox(session, against, state, hand)?
                    } else if name == crate::hopper::compost::ID {
                        self.use_composter(session, against, state, hand)?
                    } else if name == crate::chunk::pot::ID {
                        if suppress {
                            false
                        } else {
                            self.use_pot(session, against, state, hand)?
                        }
                    } else if name == crate::chunk::SHELF {
                        self.use_shelf(session, against, state, hand, face, hit)?
                    } else {
                        self.use_anchor(session, against, state, hand)?
                    };
                    used || (allowed
                        && !decision.deny_item
                        && self.place_hit(session, pos, hand, face, hit, inside)?)
                } else if allowed
                    && crate::chunk::Sign::entity_id(&name).is_some()
                    && let Some(state) = target.as_ref()
                {
                    self.use_sign(session, against, state, hand, face, hit)?;
                    true
                } else if hand == 0
                    && self.abilities.mode != GameMode::Spectator
                    && let Some(bed) = target
                        .as_ref()
                        .and_then(|block| crate::chunk::Bed::from_half(against, block))
                {
                    if self.use_bed(session, against, bed)? {
                        session.flush_effects(false)?;
                        self.swing_interaction(session, false, false)?;
                    }
                    true
                } else if self.abilities.mode != GameMode::Spectator
                    && let Some(clicked) = target.as_ref()
                    && ((hand == 0
                        && matches!(
                            name.as_str(),
                            "minecraft:sweet_berry_bush"
                                | "minecraft:cave_vines"
                                | "minecraft:cave_vines_plant"
                        )
                        && self.harvest_berries(session, against, clicked, face)?)
                        || self.use_cauldron(session, against, clicked, hand, face)?)
                {
                    true
                } else if hand == 0
                    && self.abilities.mode != GameMode::Spectator
                    && matches!(
                        redstone::kind(&name),
                        Kind::Lever
                            | Kind::Trapdoor
                            | Kind::Note
                            | Kind::Daylight
                            | Kind::Door
                            | Kind::Gate
                            | Kind::Button(_)
                            | Kind::Wire
                            | Kind::Repeater
                            | Kind::Comparator
                    )
                    && (!matches!(
                        redstone::kind(&name),
                        Kind::Wire | Kind::Repeater | Kind::Comparator | Kind::Daylight
                    ) || self.abilities.mode.may_build())
                    && !(name == redstone::music::NOTE
                        && face == 1
                        && self.inventory[held]
                            .as_ref()
                            .is_some_and(|item| redstone::kind(&item.id) == Kind::Skull))
                {
                    match session.world.use_switch(
                        &session.view,
                        against,
                        target.as_ref().unwrap(),
                        session.slot.id,
                        self.pose.rotation[0],
                    )? {
                        world::SwitchUse::Consumed => {
                            if name == redstone::music::NOTE {
                                self.stats.custom(session, "minecraft:tune_noteblock", 1);
                            }
                            // An already powered button consumes the click without a swing.
                            if !matches!(redstone::kind(&name), Kind::Button(_))
                                || !target
                                    .as_ref()
                                    .and_then(|state| state.property("powered"))
                                    .is_some_and(|value| *value == "true")
                            {
                                self.swing_interaction(session, false, true)?;
                            }
                            true
                        }
                        world::SwitchUse::Pass => {
                            allowed
                                && !decision.deny_item
                                && self.place_hit(session, pos, hand, face, hit, inside)?
                        }
                        // Correct the switch below without redirecting a
                        // stale click to an adjacent block placement.
                        world::SwitchUse::Stale => true,
                    }
                } else if self.abilities.mode != GameMode::Spectator
                    && let Some(clicked) = target.as_ref()
                    && self.use_special(
                        session,
                        against,
                        clicked,
                        hand,
                        allowed && !decision.deny_item,
                    )?
                {
                    true
                } else if name == "minecraft:ender_chest" {
                    self.open_ender_chest(session, against)?
                } else if matches!(name.as_str(), "minecraft:chest" | "minecraft:barrel")
                    || crate::chunk::ChestPair::named_variant(&name)
                    || crate::chunk::StorageGrid::dispenser_item(&name)
                    || crate::player_data::Item::shulker_box_id(&name)
                {
                    self.open_chest(session, against)?
                } else if name == crate::chunk::LECTERN
                    && let Some(state) = target.as_ref()
                {
                    self.use_lectern(session, against, state, hand)?
                } else if name == crate::chunk::HOPPER {
                    self.open_hopper(session, against)?
                } else if matches!(
                    name.as_str(),
                    "minecraft:stonecutter"
                        | "minecraft:cartography_table"
                        | "minecraft:smithing_table"
                        | "minecraft:grindstone"
                        | "minecraft:loom"
                ) || crate::anvil::is_anvil(&name)
                {
                    self.open_combiner(session, against, &name)?
                } else if name == crate::brewing::STAND {
                    self.open_brewing(session, against)?
                } else if name == "minecraft:enchanting_table" {
                    self.open_enchanting(session, against)?
                } else if name == crate::chunk::BEACON {
                    self.open_beacon(session, against)?
                } else if name == crate::chunk::CRAFTER {
                    self.open_crafter(session, against)?
                } else if name == "minecraft:crafting_table" {
                    self.open_workbench(session, against)?
                } else if crate::furnace::FurnaceKind::from_block(&name).is_some() {
                    self.open_furnace(session, against)?
                } else {
                    allowed
                        && !decision.deny_item
                        && self.place_hit(session, pos, hand, face, hit, inside)?
                };
                if block_item && decision.deny_item && !decision.deny_block {
                    self.force_held_slot(session, held)?;
                }
                handled
            }
            _ => false,
        };
        session.flush()?;
        if let Some(against) = clicked {
            // ServerGamePacketListenerImpl.handleUseItemOn sends both states
            // to the actor even on a veto or an unchanged container refill.
            session.correct(against)?;
            session.correct(pos)?;
        } else if !handled && !matches!(action, Action::Place(..)) {
            session.correct(pos)?;
        }
        let conn = &mut *session.conn;
        let mut ack = Vec::new();
        put_varint(&mut ack, sequence as usize);
        conn.send(4, &ack)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BlockInteraction {
    Allowed,
    SpawnProtected,
    OutsideBorder,
}

impl Session<'_> {
    pub(super) fn block_interaction(&self, pos: [i32; 3]) -> BlockInteraction {
        if self.spawn_protected(pos) {
            BlockInteraction::SpawnProtected
        } else if self
            .world
            .border_at(self.level_time.game_time())
            .contains_block(self.world.border.limit, pos)
        {
            BlockInteraction::Allowed
        } else {
            BlockInteraction::OutsideBorder
        }
    }

    pub(super) fn spawn_protected(&self, pos: [i32; 3]) -> bool {
        self.world
            .spawn_protection
            .as_ref()
            .is_some_and(|p| p.applies(pos, self.slot.profile_id))
    }

    pub(super) fn send_spawn_protection(&mut self, [x, y, z]: [i32; 3]) -> io::Result<()> {
        self.build_warning(
            "build.spawn_protection",
            crate::nbt::Tag::String(format!("{x}, {y}, {z}").into()),
        )
    }

    fn build_warning(&mut self, key: &str, argument: crate::nbt::Tag) -> io::Result<()> {
        use crate::nbt::{self, Compound, Tag};
        let mut message = Compound::new();
        message.insert("translate", Tag::String(key.into()));
        message.insert("color", Tag::String("red".into()));
        message.insert("with", Tag::List(vec![argument]));
        let mut payload = nbt::write_network(&Tag::Compound(message)).map_err(io::Error::other)?;
        payload.push(1); // Overlay messages are visible even with chat hidden.
        self.conn.send(124, &payload)
    }

    pub(super) fn correct(&mut self, pos: [i32; 3]) -> io::Result<()> {
        if let Some(current) = self.view.block(pos) {
            let block = self
                .registry
                .block_id(&current)
                .ok_or_else(|| invalid("unknown block state"))?;
            let mut payload = pack(pos).to_be_bytes().to_vec();
            put_varint(&mut payload, block as usize);
            self.conn.send(8, &payload)?;
        }
        Ok(())
    }

    pub(super) fn flush_effects(&mut self, sounds_only: bool) -> io::Result<()> {
        if !sounds_only {
            let (packets, refresh) = self.slot.effects.block_updates();
            if refresh && self.send_distance() != 0 {
                self.core_refresh.extend(world::grid(self.view.anchor()));
            }
            let mut batch = BlockBatch::new();
            let mut packets = packets.into_iter().peekable();
            while let Some(packet) = packets.next() {
                if packet.id == BLOCK_UPDATE {
                    let block = crate::protocol_game::ClientboundBlockUpdatePacket::decode(
                        &packet.payload,
                    )?;
                    let entity = packets.next_if(|next| {
                        next.id == crate::protocol::sign::BLOCK_ENTITY_DATA
                            && next.payload.get(..8) == packet.payload.get(..8)
                    });
                    batch.insert(block.pos, block.state_id, entity);
                } else {
                    self.send_effect_block_batch(std::mem::replace(&mut batch, BlockBatch::new()))?;
                    self.conn.send(packet.id, &packet.payload)?;
                }
            }
            self.send_effect_block_batch(batch)?;
        }
        let mut pushed = None;
        for (effect, impulse) in self.slot.effects.deliveries(sounds_only)? {
            self.conn.send(effect.id, &effect.payload)?;
            if let Some(delta) = impulse {
                let velocity = pushed.get_or_insert([0.; 3]);
                for (value, change) in velocity.iter_mut().zip(delta) {
                    *value += change;
                }
            }
        }
        if let Some(velocity) = pushed {
            // pushFromExplosion sets needsSync only. The recipient already
            // applied each impulse from ClientboundExplodePacket.
            self.tracked_motion(velocity, false)?;
        }
        Ok(())
    }

    fn send_effect_block_batch(&mut self, batch: BlockBatch<Arc<Packet>>) -> io::Result<()> {
        for (section, changes) in batch.0 {
            let packet = section_block_packet(section, &changes)?;
            self.conn.send(packet.id, &packet.payload)?;
            for entity in changes.into_values().filter_map(|(_, entity)| entity) {
                self.conn.send(entity.id, &entity.payload)?;
            }
        }
        Ok(())
    }

    pub(super) fn flush(&mut self) -> io::Result<()> {
        self.flush_effects(false)?;
        self.flush_biomes()?;
        let hidden = self.send_distance() == 0;
        if self.view.resubscribe_blocks() && !hidden {
            self.core_refresh.extend(world::grid(self.view.anchor()));
        }
        let mut relight = false;
        let mut batch = BlockBatch::new();
        let mut fizz = Vec::new();
        for update in self.view.block_changes() {
            if hidden {
                continue;
            }
            let chunk = ChunkPos::new(update.pos[0] >> 4, update.pos[2] >> 4);
            if self.core_refresh.contains(&chunk) {
                continue;
            }
            let Some(revision) = self.revisions.get_mut(&chunk) else {
                if world::visible(self.view.anchor(), chunk) {
                    self.core_refresh.insert(chunk);
                } else {
                    self.core_refresh.extend(world::grid(self.view.anchor()));
                }
                continue;
            };
            // An overlap or a replacement snapshot may already include this edit.
            let advance = update.revision.wrapping_sub(*revision) as i64;
            if advance <= 0 {
                continue;
            }
            if advance != 1 {
                self.core_refresh.insert(chunk);
                continue;
            }
            let (state, entity, effect) =
                match prepare_block_details(self.conn, self.registry, &update) {
                    Ok(details) => details,
                    Err(error) => {
                        streaming::report_terrain_error("Preparing block update", &error);
                        self.core_refresh.insert(chunk);
                        continue;
                    }
                };
            batch.insert(update.pos, state, entity);
            fizz.extend(effect);
            *revision = update.revision;
            relight |= update.relight;
        }
        for (section @ [x, _, z], changes) in batch.0 {
            let frame = match section_block_packet(section, &changes)
                .and_then(|packet| self.conn.prepare(packet.id, &packet.payload))
            {
                Ok(frame) => frame,
                Err(error) => {
                    streaming::report_terrain_error("Preparing section block update", &error);
                    self.core_refresh.insert(ChunkPos::new(x, z));
                    continue;
                }
            };
            self.conn.send_prepared(&frame)?;
            for entity in changes.into_values().filter_map(|(_, entity)| entity) {
                self.conn.send_prepared(&entity)?;
            }
        }
        for frame in fizz {
            self.conn.send_prepared(&frame)?;
        }
        if self.view.resubscribe_blocks() && !hidden {
            self.core_refresh.extend(world::grid(self.view.anchor()));
        }
        if !hidden && (relight || !self.core_refresh.is_empty()) {
            let chunks = world::grid(self.view.anchor())
                .map(|pos| self.view.chunk(pos).expect("subscribed chunk"))
                .collect::<Vec<_>>();
            if self.core_refresh.is_empty() {
                self.relight(&chunks)?;
            } else {
                self.refresh_core(&chunks)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol_game::{CLIENTBOUND_TEMPLATE, game_packet_types};

    #[test]
    #[ignore = "requires vanilla registry snapshot"]
    fn dirt_on_stone_dispatches_interaction_before_placement() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let settings = PlaySettings {
            default_mode: GameMode::Creative,
            ..Default::default()
        };
        let (mut world, executor) = World::configured(root.path(), &settings)?;
        world.registry = Some(registry.clone());
        let time = time::Time::start(root.path(), &registry, &world, None)?;
        let roster = Roster::default();
        world.effects.attach(roster.entities())?;
        let support = [42, 65, 40];
        let placed = [42, 65, 41];
        let stack = Item::new("minecraft:dirt", 8)?;
        let (send, order) = mpsc::channel();
        world.block_interact_events = Some(Arc::new({
            let send = send.clone();
            let stack = stack.clone();
            let attempt = std::sync::atomic::AtomicUsize::new(0);
            move |event| {
                assert!(event.owner.owns(CENTER));
                assert_eq!(event.click.pos, support);
                assert_eq!(event.click.face, 3);
                assert_eq!(event.click.hand, 0);
                assert_eq!(event.click.hit, [0.5, 0.5, 1.]);
                assert_eq!(event.click.item.as_ref(), Some(&stack));
                assert_eq!(
                    *event.chunk.block(42, 65, 40).unwrap().name(),
                    "minecraft:stone"
                );
                send.send("interact").unwrap();
                let attempt = attempt.fetch_add(1, Ordering::Relaxed);
                match attempt {
                    0 => events::BlockUse {
                        deny_block: false,
                        deny_item: true,
                    },
                    1 => events::BlockUse::DENY,
                    2 => events::BlockUse::default(),
                    _ => events::BlockUse {
                        deny_block: true,
                        deny_item: false,
                    },
                }
            }
        }));
        world.events = Some(Arc::new({
            let first = AtomicBool::new(true);
            move |event| {
                assert!(event.owner.owns(CENTER));
                assert_eq!(event.pos, placed);
                let placement = event.place.unwrap();
                assert_eq!(placement.against, support);
                assert_eq!(placement.item.count, 8);
                send.send("place").unwrap();
                // Veto the first placement proposal, after the click event.
                !first.swap(false, Ordering::Relaxed)
            }
        }));
        let profile = Profile {
            name: "Builder".into(),
            id: [12; 16],
            properties: Vec::new(),
        };
        let slot = roster.reserve(&world, &profile)?.unwrap();
        let (view, _) = world.watch(CENTER)?;
        world.set_block(&view, support, BlockState::new("minecraft:stone"))?;
        let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut player = Player {
            abilities: PlayerAbilities::new(GameMode::Creative),
            waiting: false,
            ..Default::default()
        };
        player.client_load.confirm();
        player.pose.pos = [42.5, 65., 43.5];
        player.inventory[0] = Some(stack.clone());
        session.refresh(&player)?;

        for (sequence, expected, events) in [
            (1, "minecraft:air", &["interact"][..]),
            (2, "minecraft:air", &["interact"]),
            (3, "minecraft:air", &["interact", "place"]),
            (4, "minecraft:dirt", &["interact", "place"]),
        ] {
            let mut packet = vec![0];
            packet.extend(pack(support).to_be_bytes());
            packet.push(3);
            for axis in [0.5_f32, 0.5, 1.] {
                packet.extend(axis.to_be_bytes());
            }
            packet.extend([0, 0, sequence]);
            player.interact(66, &packet, &mut session)?;
            assert_eq!(order.try_iter().collect::<Vec<_>>(), events);
            assert_eq!(*session.view.block(placed).unwrap().name(), expected);
            assert_eq!(player.inventory[0].as_ref(), Some(&stack));
        }
        drop(session);
        drop(slot);
        executor.shutdown().unwrap();
        Ok(())
    }

    fn with_builder(
        run: impl FnOnce(Player, &mut Session<'_>) -> io::Result<()>,
    ) -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
        let settings = PlaySettings::default();
        let (mut world, executor) = World::configured(root.path(), &settings)?;
        world.registry = Some(registry.clone());
        world.install_ground(
            root.path(),
            registry.clone(),
            Default::default(),
            Default::default(),
        )?;
        let time = time::Time::start(root.path(), &registry, &world, None)?;
        world.time = Some(time.clone());
        let roster = Roster::default();
        world.install_circuit(false, 1_000_000, None);
        world.install_mobs(
            root.path(),
            registry.clone(),
            roster.entities(),
            &settings,
            false,
        )?;
        let slot = roster
            .reserve(
                &world,
                &Profile {
                    name: "Builder".into(),
                    id: [8; 16],
                    properties: vec![],
                },
            )?
            .unwrap();
        world.install_placement_events(None);
        let (view, _) = world.watch(CENTER)?;
        world
            .live
            .control(CENTER)
            .unwrap()
            .post(crate::tick::Action::Pause)
            .unwrap();
        let mut conn = Connection::new(transport::Transport::Memory(std::io::Cursor::default()));
        let mut session = Session::new(&mut conn, &registry, &world, &slot, &time, &settings, view);
        let mut player = Player {
            abilities: PlayerAbilities::new(GameMode::Survival),
            waiting: false,
            ..Default::default()
        };
        player.client_load.confirm();
        player.pose.pos = [42.5, 71., 44.];
        player.pose.rotation = [-90., 0.];
        session.refresh(&player)?;
        let result = run(player, &mut session);
        drop(session);
        executor.shutdown().unwrap();
        result
    }

    #[test]
    fn live_border_rejects_mining_and_block_use_even_for_creative_players() -> io::Result<()> {
        with_builder(|mut player, session| {
            let clicked = [42, 71, 41];
            let placed = [42, 71, 42];
            let stone = BlockState::new("minecraft:stone");
            session
                .world
                .set_block(&session.view, clicked, stone.clone())?;
            player.abilities = PlayerAbilities::new(GameMode::Creative);
            player.inventory[0] = Some(Item::new("minecraft:dirt", 4)?);

            let use_on = |border_flag, sequence| {
                let mut packet = vec![0];
                packet.extend(pack(clicked).to_be_bytes());
                packet.push(3);
                for axis in [0.5_f32, 0.5, 1.] {
                    packet.extend(axis.to_be_bytes());
                }
                packet.extend([0, border_flag, sequence]);
                packet
            };
            let mine = |sequence| {
                let mut packet = vec![0];
                packet.extend(pack(clicked).to_be_bytes());
                packet.extend([3, sequence]);
                packet
            };
            let border = &session.world.border;
            let now = session.level_time.game_time();
            border.edit(now, |state| {
                state.center_x = 40.;
                state.center_z = 40.;
                state.size = 4.;
                state.lerp_target = 4.;
            });
            assert_eq!(
                session.block_interaction(clicked),
                BlockInteraction::OutsideBorder
            );
            player.interact(41, &mine(1), session)?;
            player.interact(66, &use_on(0, 2), session)?;
            assert_eq!(session.view.block(clicked), Some(stone));
            assert!(
                session
                    .view
                    .block(placed)
                    .is_some_and(|s| session.registry.is_air(&s))
            );

            border.edit(now, |state| {
                state.size = 8.;
                state.lerp_target = 8.;
            });
            assert_eq!(
                session.block_interaction(clicked),
                BlockInteraction::Allowed
            );
            player.interact(66, &use_on(1, 3), session)?;
            assert!(
                session
                    .view
                    .block(placed)
                    .is_some_and(|s| *s.name() == "minecraft:dirt")
            );
            player.interact(41, &mine(4), session)?;
            assert!(
                session
                    .view
                    .block(clicked)
                    .is_some_and(|s| session.registry.is_air(&s))
            );
            Ok(())
        })
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn living_mob_blocks_hand_and_farm_placement_before_debit() -> io::Result<()> {
        with_builder(|mut player, session| {
            let world = session.world;
            let view = &session.view;
            let support = [42, 70, 41];
            let target = [42, 71, 41];
            world.set_block(view, support, BlockState::new("minecraft:sand"))?;
            world.set_block(view, [41, 70, 41], BlockState::new("minecraft:stone"))?;
            world.summon(view, "minecraft:cow", [42.5, 71., 41.5])?;
            for name in ["stone", "cactus"] {
                let stack = Item::new(name, 2)?;
                player.inventory[0] = Some(stack.clone());
                assert!(!player.place(session, target, 0, 1, [0.5, 1., 0.5])?);
                assert_eq!(player.inventory[0].as_ref(), Some(&stack));
                assert_eq!(*session.view.block(target).unwrap().name(), "minecraft:air");
            }
            // Only the bed head reaches the cow. Neither half may be published.
            let foot = [41, 71, 41];
            player.inventory[0] = Some(Item::new("red_bed", 1)?);
            assert!(!player.place(session, foot, 0, 1, [0.5; 3])?);
            for cell in [foot, target] {
                assert_eq!(*session.view.block(cell).unwrap().name(), "minecraft:air");
            }
            assert!(player.inventory[0].is_some());
            // The torch has no collision even in the occupied cell.
            player.inventory[0] = Some(Item::new("torch", 1)?);
            assert!(player.place(session, target, 0, 1, [0.5; 3])?);
            player.inventory[0] = Some(Item::new("stone", 2)?);
            assert!(player.place(session, [41, 71, 41], 0, 1, [0.5, 1., 0.5])?);
            assert_eq!(player.inventory[0].as_ref().unwrap().count, 1);
            Ok(())
        })
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn scaffold_click_extends_through_a_tower_and_schedules_an_unstable_tip() -> io::Result<()> {
        use crate::nbt::Tag;
        use world::farming::scaffold;
        with_builder(|mut player, session| {
            let base = [40, 71, 42];
            let world = session.world;
            world.set_block(
                &session.view,
                [40, 70, 42],
                BlockState::new("minecraft:stone"),
            )?;
            player.inventory[0] = Some(Item::new(scaffold::ID, 20)?);
            assert!(player.place(session, base, 0, 1, [0.5; 3])?);
            let click = |player: &mut Player, session: &mut Session<'_>, face, inside| {
                let mut packet = vec![0];
                packet.extend(pack(base).to_be_bytes());
                packet.push(face);
                packet.extend([0; 12]);
                packet.extend([inside, 0, 1]);
                player.interact(66, &packet, session)
            };
            for y in 72..=80 {
                click(&mut player, session, 5, 0)?;
                assert_eq!(
                    session.view.block([40, y, 42]),
                    Some(scaffold::state(0, false, false))
                );
            }
            world.set_block(
                &session.view,
                [39, 71, 42],
                BlockState::new("minecraft:water").with_property("level", "0"),
            )?;
            player.motion.shift = true;
            click(&mut player, session, 5, 1)?;
            assert_eq!(
                session.view.block([39, 71, 42]),
                Some(scaffold::state(1, true, true))
            );
            player.motion.shift = false;
            for x in 41..=47 {
                click(&mut player, session, 1, 0)?;
                assert_eq!(
                    session.view.block([x, 71, 42]),
                    Some(scaffold::state((x - 40) as u8, true, false))
                );
            }
            click(&mut player, session, 1, 0)?;
            assert_eq!(player.inventory[0].as_ref().unwrap().count, 2);
            let chunk = session.view.chunk(CENTER).unwrap();
            assert!(chunk.block_ticks().unwrap().iter().any(|entry| {
                let Tag::Compound(tick) = entry else {
                    return false;
                };
                tick.get("i") == Some(&Tag::String(scaffold::ID.into()))
                    && tick.get("x") == Some(&Tag::Int(47))
                    && tick.get("t") == Some(&Tag::Int(1))
            }));
            assert!(world.falling_snapshot(CENTER).is_empty());
            world
                .live
                .control(CENTER)
                .unwrap()
                .post(crate::tick::Action::Play)
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                if let Some(fall) = world
                    .falling_snapshot(CENTER)
                    .into_iter()
                    .find(|f| f.start == [47, 71, 42])
                {
                    assert_eq!(fall.state, scaffold::state(7, true, false));
                    break;
                }
                assert!(Instant::now() < deadline, "unstable scaffold never fell");
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(())
        })
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn scaffold_allows_in_body_placement_and_sneaking_through_the_deck() -> io::Result<()> {
        use world::farming::scaffold;
        with_builder(|mut player, session| {
            let pos = [42, 71, 44];
            session.world.set_block(
                &session.view,
                [42, 70, 44],
                BlockState::new("minecraft:stone"),
            )?;
            player.pose.pos = [42.5, 71., 44.5];
            player.inventory[0] = Some(Item::new(scaffold::ID, 1)?);
            assert!(player.place(session, pos, 0, 1, [0.5; 3])?);
            assert!(player.inventory[0].is_none());
            let top = [42.5, 72., 44.5];
            player.pose.pos = top;
            let mut movement: Vec<_> = [42.5_f64, 71.9, 44.5]
                .into_iter()
                .flat_map(f64::to_be_bytes)
                .collect();
            movement.push(0);
            let requested = player.decode_movement(30, &movement)?;
            assert!(player.checked_movement(30, requested, session)?);
            assert_eq!(player.pose.pos, top);
            // Confirming the correction with the same obstructed position
            // must trigger another correction. Sneaking then permits descent.
            let ack = |id| {
                let mut payload = Vec::new();
                put_varint(&mut payload, id as usize);
                payload.extend(requested.pos.into_iter().flat_map(f64::to_be_bytes));
                payload.extend([0; 8]);
                Packet { id: 0, payload }
            };
            let first = player.teleport;
            player.handle(ack(first), session).unwrap();
            assert!(player.waiting);
            assert_eq!(player.teleport, first + 1);
            assert_eq!(player.pose.pos, top);
            player.motion.shift = true;
            player.handle(ack(player.teleport), session).unwrap();
            assert!(!player.waiting);
            assert_eq!(player.pose.pos, requested.pos);
            let lower = Pose {
                pos: [42.5, 71.5, 44.5],
                ..requested
            };
            assert!(!player.checked_movement(30, lower, session)?);
            assert_eq!(player.pose.pos, lower.pos);
            Ok(())
        })
    }

    #[test]
    #[ignore = "requires the vanilla registry snapshot"]
    fn cactus_flower_hand_placement_checks_support_before_debit() -> io::Result<()> {
        with_builder(|mut player, session| {
            let flower = "minecraft:cactus_flower";
            player.inventory[0] = Some(Item::new(flower, 3)?);
            let stone = BlockState::new("minecraft:stone");
            session
                .world
                .set_block(&session.view, [40, 71, 41], stone.clone())?;
            assert!(!player.place(session, [40, 71, 42], 0, 3, [0.5; 3])?);
            assert_eq!(player.inventory[0].as_ref().unwrap().count, 3);
            for (x, support) in [
                (40, stone),
                (
                    42,
                    BlockState::new("minecraft:farmland").with_property("moisture", "0"),
                ),
                (
                    44,
                    BlockState::new("minecraft:cactus").with_property("age", "0"),
                ),
            ] {
                session.world.set_block(
                    &session.view,
                    [x, 69, 42],
                    BlockState::new("minecraft:sand"),
                )?;
                session
                    .world
                    .set_block(&session.view, [x, 70, 42], support)?;
                let target = [x, 71, 42];
                assert!(player.place(session, target, 0, 1, [0.5; 3])?);
                assert_eq!(session.view.block(target), Some(BlockState::new(flower)));
            }
            assert!(player.inventory[0].is_none());
            Ok(())
        })
    }

    #[test]
    fn section_batch_matches_protocol_777_wire_bytes() -> io::Result<()> {
        let mut batch = BlockBatch::new();
        batch.insert([-6, 44, -37], 12, Some("old entity"));
        batch.insert([-15, 35, -46], 700_000, None);
        batch.insert([-6, 44, -37], 300, Some("latest entity"));
        let changes = &batch.0[&[-1, 2, -3]];
        let packet = section_block_packet([-1, 2, -3], changes)?;

        assert_eq!(packet.id, 86);
        assert_eq!(
            CLIENTBOUND_TEMPLATE
                .by_id(packet.id as i32)
                .unwrap()
                .packet_type,
            game_packet_types::CLIENTBOUND_SECTION_BLOCKS_UPDATE
        );
        assert_eq!(
            packet.payload,
            [
                0xff, 0xff, 0xff, 0xff, 0xff, 0xd0, 0x00, 0x02, 0x02, 0xa3, 0x82, 0x98, 0xd7, 0x0a,
                0xbc, 0x95, 0x4b
            ]
        );
        assert_eq!(
            ClientboundSectionBlocksUpdatePacket::decode(&packet.payload)?,
            ClientboundSectionBlocksUpdatePacket {
                section_pos: SectionPos { x: -1, y: 2, z: -3 },
                changes: vec![
                    SectionBlockChange {
                        relative_pos: 0x123,
                        state_id: 700_000
                    },
                    SectionBlockChange {
                        relative_pos: 0xabc,
                        state_id: 300
                    },
                ],
            }
        );
        assert_eq!(changes[&0xabc].1, Some("latest entity"));
        Ok(())
    }

    #[test]
    fn sections_split_at_chunk_and_height_boundaries_and_keep_single_updates() -> io::Result<()> {
        let mut batch = BlockBatch::<()>::new();
        batch.insert([-1, -1, -1], 5, None);
        batch.insert([-1, 0, -1], 6, None);
        batch.insert([0, -1, -1], 7, None);
        batch.insert([-1, -1, -1], 8, None);
        assert_eq!(batch.0.len(), 3);
        let packet = section_block_packet([-1, -1, -1], &batch.0[&[-1, -1, -1]])?;
        assert_eq!(packet.id, 8);
        assert_eq!(
            packet.payload,
            [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 8]
        );
        Ok(())
    }

    #[test]
    fn signed_block_positions_and_faces_round_trip() {
        for p in [
            [-33554432, -2048, 33554431],
            [1, 2, 3],
            [40, 63, 42],
            [-1, 2047, -1],
        ] {
            assert_eq!(unpack(pack(p)), p);
        }
        let mut player = Player::default();
        player.inventory[0] = Some(Item::new("minecraft:stone", 1).unwrap());
        for (index, face) in FACES.iter().enumerate() {
            let mut data = vec![0];
            data.extend(pack([40, 63, 42]).to_be_bytes());
            data.push(index as u8);
            data.extend([0; 14]);
            put_varint(&mut data, 300);
            let action = player.decode_action(66, &data).unwrap();
            assert_eq!(action.pos, [40 + face[0], 63 + face[1], 42 + face[2]]);
            assert_eq!(action.sequence, 300);
            assert!(matches!(action.action, Action::Place(0, f) if f == index));
            for i in 0..data.len() {
                assert!(player.decode_action(66, &data[..i]).is_err());
            }
        }
    }
}
