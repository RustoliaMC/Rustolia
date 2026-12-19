use super::*;
use crate::redstone::{self, Kind};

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
        hand: u32,
        face: usize,
    ) -> Option<BlockState> {
        let registry = session.registry;
        let item = match hand {
            0 => self.inventory[self.selected].as_ref()?,
            1 => self.inventory[40].as_ref()?,
            _ => return None,
        };
        let kind = redstone::kind(&item.id);
        if crate::chunk::Campfire::named(&item.id) {
            let old = session.view.block(pos)?;
            let fluid = registry.fluid_state(registry.chunk_metadata(&old)?.fluid_state)?;
            let wet = fluid.name == "minecraft:water";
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
            return placing::placement(session, item, pos, face, self.pose.rotation);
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
            let old = session.view.block(pos)?;
            let fluid = registry.fluid_state(registry.chunk_metadata(&old)?.fluid_state)?;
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
            let old = session.view.block(pos)?;
            let fluid = registry.fluid_state(registry.chunk_metadata(&old)?.fluid_state)?;
            let heading = ((self.pose.rotation[0] / 90. + 0.5).floor() as i32 & 3) as usize;
            let state = BlockState::new(item.id.as_str())
                .with_property("facing", ["north", "east", "south", "west"][heading])
                .with_property("hydration", "0")
                .with_property("waterlogged", (fluid.name == "minecraft:water").to_string());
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
            let water = *session.view.block(pos)?.name() == "minecraft:water";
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
            let water = *session.view.block(pos)?.name() == "minecraft:water";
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
            let state = redstone::placement::torch(pos, face, self.pose.rotation, |p| {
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
            let state =
                redstone::placement::control(&item.id, pos, face, self.pose.rotation, |p| {
                    session
                        .view
                        .block(p)
                        .and_then(|s| registry.chunk_metadata(&s))
                        .map_or(0, |s| s.sturdy_faces)
                })?;
            registry.block_id(&state)?;
            return Some(state);
        }
        if crate::chunk::statue::named(&item.id)
            && (!session.world.copied() || session.world.in_place_java())
        {
            let heading = (self.pose.rotation[0] * 4. / 360. + 0.5).floor() as i32 & 3;
            let old = session.view.block(pos)?;
            let wet = registry
                .fluid_state(registry.chunk_metadata(&old)?.fluid_state)?
                .name
                == "minecraft:water";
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
                    .is_some_and(|s| registry.is_air(&s))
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
                session
                    .view
                    .block(pos)
                    .is_some_and(|v| *v.name() == "minecraft:water"),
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
                oriented.with_property("waterlogged", "false")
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
        let (pos, target, state) = if turtle_egg
            && !self.motion.shift
            && let Some((at, old)) = [against, pos].into_iter().find_map(|at| {
                let state = session.view.block(at)?;
                (*state.name() == world::farming::turtle::EGGS
                    && world::farming::turtle::count(&state) < 4)
                    .then_some((at, state))
            }) {
            let count = world::farming::turtle::count(&old) + 1;
            let state = old.clone().with_property("eggs", count.to_string());
            (at, old, state)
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
            let Some(state) = self.placeable(session, pos, hand, face) else {
                return Ok(false);
            };
            let Some(target) = session.view.block(pos) else {
                return Ok(false);
            };
            if !session.registry.is_air(&target)
                && !(*target.name() == "minecraft:water"
                    && (pot
                        || conduit
                        || sensor
                        || crate::chunk::Campfire::block(&state)
                        || *state.name() == world::farming::DRIED_GHAST
                        || *state.name() == "minecraft:chest"
                        || world::farming::gravity::powder(&state)
                        || (placing::handles(&item.id)
                            && state.property("waterlogged").is_some_and(|v| *v == "true"))))
            {
                return Ok(false);
            }
            (pos, target, state)
        };
        if !self.in_reach(pos) {
            return Ok(false);
        }
        // CraftEventFactory.canBuild also checks the placed block. A click
        // outside the protected square can target a neighbor inside it.
        if session.spawn_protected(pos) {
            self.send_slot(session.conn, session.registry, index)?;
            return Ok(false);
        }
        let Some(metadata) = session.registry.chunk_metadata(&state) else {
            return Ok(false);
        };
        let boxes = &metadata.collision;
        let origin = if spike {
            crate::play::world::farming::pointed::origin(pos)
        } else {
            pos.map(f64::from)
        };
        let companion = if door {
            Some((
                redstone::offset(pos, 1),
                state.clone().with_property("half", "upper"),
            ))
        } else {
            crate::chunk::Bed::from_half(pos, &state).map(|bed| {
                let [_, head] = bed.states();
                (bed.head, head)
            })
        };
        let peers = session.slot.others();
        let players = std::iter::once((self.pose, self.geometry())).chain(
            peers
                .values()
                .filter(|peer| peer.mode != GameMode::Spectator)
                .filter_map(|peer| peer.pose.map(|(pose, _)| (pose, peer.metadata.geometry()))),
        );
        for (player, stance) in players {
            let body = stance.body(player.pos);
            if boxes.iter().any(|b| b.translated(origin).intersects(&body))
                || companion.as_ref().is_some_and(|(at, state)| {
                    session.registry.chunk_metadata(state).is_none_or(|m| {
                        m.collision
                            .iter()
                            .any(|b| b.translated(at.map(f64::from)).intersects(&body))
                    })
                })
            {
                return Ok(false);
            }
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
        let mut border = 0;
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
            let [_, border_flag] = read::<2>(&mut data)?;
            border = border_flag;
            Action::Place(action, face)
        };
        let sequence = varint(&mut data, 5)?;
        end(data)?;
        let action = if border != 0
            && sequence <= i32::MAX as u32
            && hit.iter().all(|axis| (-1.0..=2.0).contains(axis))
        {
            Action::Ignored
        } else {
            action
        };
        Ok(Interaction {
            pos,
            hit,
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
        // UseItemOn names the clicked block. The placement candidate is its
        // neighbor, which can be in reach even when the clicked block is not.
        let clicked = match action {
            Action::Place(hand, face) if hand <= 1 => {
                let against = std::array::from_fn(|i| pos[i] - FACES[face][i]);
                self.in_reach(against).then_some(against)
            }
            _ => None,
        };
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
                    && session.spawn_protected(against) =>
            {
                session.send_spawn_protection(against)?;
                let index = if hand == 0 { self.selected } else { 40 };
                self.send_slot(session.conn, session.registry, index)?;
                false
            }
            Action::Place(hand, face)
                if !self.waiting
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
                let on_cooldown = self.inventory[held]
                    .as_ref()
                    .is_some_and(|item| self.on_item_cooldown(item));
                self.life.clicked_item = None;
                let decision = if eye
                    || usable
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
                if decision.deny_block {
                    if name == world::farming::cake::CAKE {
                        self.life.sent = None;
                        self.sync_health(session)?;
                    }
                    self.force_held_slot(session, held)?;
                    true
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
                    allowed && !decision.deny_item && self.place(session, pos, hand, face, hit)?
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
                            && self.place(session, pos, hand, face, hit)?)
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
                        && self.place(session, pos, hand, face, hit)?)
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
                                && self.place(session, pos, hand, face, hit)?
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
                    allowed && !decision.deny_item && self.place(session, pos, hand, face, hit)?
                }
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

impl Session<'_> {
    pub(super) fn spawn_protected(&self, pos: [i32; 3]) -> bool {
        self.world
            .spawn_protection
            .as_ref()
            .is_some_and(|p| p.applies(pos, self.slot.profile_id))
    }

    pub(super) fn send_spawn_protection(&mut self, [x, y, z]: [i32; 3]) -> io::Result<()> {
        use crate::nbt::{self, Compound, Tag};
        let mut message = Compound::new();
        message.insert("translate", Tag::String("build.spawn_protection".into()));
        message.insert("color", Tag::String("red".into()));
        message.insert(
            "with",
            Tag::List(vec![Tag::String(format!("{x}, {y}, {z}").into())]),
        );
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
