//! World runtimes share player identity, maps, the player list and scores.
//! Terrain, entities and rules are local. Paper can share the clock manager.
use super::*;
use super::roster::{Pose, Slot};
use crate::climate::BiomePreset;
use crate::generation::{CustomGenerator, DataPackWorldgen, Generator};
use crate::level::BuiltinDimension;
use crate::player_data::PlayerData;
use std::path::PathBuf;
mod pearls;
mod unload;
#[cfg(test)]
mod live_tests;
pub(super) use unload::Mount;
pub use unload::{WorldUnloadAccess, WorldUnloadResult};
pub(super) mod transfer;

pub(super) struct Mounted {
    pub world: Arc<World>,
    pub settings: PlaySettings,
    pub directory: PathBuf,
}

pub fn dimension_storage_dir(root: &Path, id: &str) -> io::Result<PathBuf> {
    crate::level::dimension_path(root, id)
}

/// Pack dimensions have arbitrary build ranges and cannot use a built-in slot.
#[derive(Default)]
pub struct Dimensions(std::collections::BTreeMap<String, (PathBuf, Arc<CustomGenerator>)>);

impl Dimensions {
    pub fn open(
        root: &Path,
        pack: &Arc<DataPackWorldgen>,
        seed: i64,
        registry: &Arc<RegistrySnapshot>,
    ) -> io::Result<Self> {
        let mut dimensions = Self::default();
        for id in pack.dimensions.keys() {
            if matches!(
                id.as_str(),
                "minecraft:overworld" | "minecraft:the_nether" | "minecraft:the_end"
            ) {
                continue;
            }
            let path = dimension_storage_dir(root, id)?;
            let generator = Generator::from_datapack_dimension(pack, id, seed, registry.clone())?;
            dimensions.0.insert(id.clone(), (path, Arc::new(generator)));
        }
        Ok(dimensions)
    }
    pub fn custom_dimensions(&self) -> impl Iterator<Item = (&str, &Path, &CustomGenerator)> {
        self.0
            .iter()
            .map(|(id, (dir, g))| (id.as_str(), dir.as_path(), g.as_ref()))
    }
}

pub(super) struct Worlds {
    custom: Dimensions,
    config_root: PathBuf,
    transfers: Option<transfer::Worker>,
    pearls: Mutex<Option<pearls::Pearls>>,
    pub levels: Vec<Mounted>,
    pub executors: Vec<Mutex<Option<Executor>>>,
    unloads: Mutex<unload::Unloads>,
    pub command_storage: command_storage::Storage,
    logins: LoginClaims,
}

#[derive(Default)]
struct LoginClaims {
    owners: Mutex<Vec<LoginOwner>>,
    released: Condvar,
}

struct LoginOwner {
    uuid: [u8; 16],
    name: String,
    socket: Option<TcpStream>,
    slot: Option<i32>,
    // None until the roster reserves a slot. False marks a bypass admission.
    counted: Option<bool>,
    closed: bool,
}

impl LoginOwner {
    fn conflicts(&self, profile: &Profile) -> bool {
        self.uuid == profile.id || self.name.eq_ignore_ascii_case(&profile.name)
    }
}

pub(super) struct Claim<'a>(&'a LoginClaims, [u8; 16]);

impl Claim<'_> {
    pub(super) fn reserve(
        &self,
        roster: &Roster,
        reserve: impl FnOnce() -> io::Result<Option<(Slot, Option<LoginDenial>)>>,
    ) -> io::Result<Option<(Slot, Option<LoginDenial>)>> {
        let mut owners = self.0.owners.lock().unwrap();
        let counted = owners
            .iter()
            .filter(|owner| owner.counted == Some(true))
            .count();
        let owner = owners
            .iter_mut()
            .find(|owner| owner.uuid == self.1)
            .expect("active login claim");
        if owner.closed {
            return Ok(None);
        }
        roster.limits.with_player_capacity(|maximum, _| {
            let reserved = reserve()?;
            if let Some((_, full)) = &reserved {
                owner.counted = Some(full.is_none() && counted < maximum);
            }
            Ok(reserved)
        })
    }

    pub(super) fn complete_configuration(
        &self,
        roster: &Roster,
        slot_id: i32,
        waived: &[LoginDenial],
    ) -> Option<LoginDenial> {
        let mut owners = self.0.owners.lock().unwrap();
        let mut counted = 0;
        let mut occupied = 0;
        for owner in owners.iter().filter(|owner| owner.uuid != self.1) {
            if let Some(ordinary) = owner.counted {
                occupied += 1;
                counted += usize::from(ordinary);
            }
        }
        let Some(owner) = owners
            .iter_mut()
            .find(|owner| owner.uuid == self.1 && !owner.closed)
        else {
            return Some(LoginDenial::text(LoginDenialKind::Other, "Duplicate login"));
        };
        let bypass = roster
            .operators
            .as_ref()
            .is_some_and(|ops| ops.can_bypass_player_limit(self.1));
        roster.limits.with_player_capacity(|maximum, capacity| {
            if occupied >= capacity || (!bypass && counted >= maximum) {
                let denial = super::reservation_denial();
                if !waived.contains(&denial) {
                    return Some(denial);
                }
            }
            owner.slot = Some(slot_id);
            None
        })
    }

    pub(super) fn clear_play_slot(&self) -> bool {
        let mut owners = self.0.owners.lock().unwrap();
        let owner = owners
            .iter_mut()
            .find(|owner| owner.uuid == self.1)
            .expect("active login claim");
        owner.slot = None;
        owner.counted = None;
        !owner.closed
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.0.owners.lock().unwrap().retain(|owner| owner.uuid != self.1);
        self.0.released.notify_all();
    }
}

impl LoginClaims {
    fn acquire(
        &self,
        profile: &Profile,
        socket: TcpStream,
        roster: &Roster,
        timeout: Duration,
    ) -> Option<Claim<'_>> {
        let deadline = Instant::now() + timeout;
        let mut owners = self.owners.lock().unwrap();
        loop {
            let mut conflict = false;
            for owner in owners.iter_mut().filter(|owner| owner.conflicts(profile)) {
                conflict = true;
                if let Some(id) = owner.slot {
                    roster.request_duplicate_disconnect(id);
                } else if !owner.closed && let Some(socket) = &owner.socket {
                    let _ = socket.shutdown(std::net::Shutdown::Both);
                    owner.closed = true;
                }
            }
            if !conflict {
                owners.push(LoginOwner {
                    uuid: profile.id,
                    name: profile.name.clone(),
                    socket: Some(socket),
                    slot: None,
                    counted: None,
                    closed: false,
                });
                return Some(Claim(self, profile.id));
            }
            let wait = deadline.checked_duration_since(Instant::now())?;
            // A listener can veto a kick. Retry while the login is pending.
            owners = self
                .released
                .wait_timeout(owners, wait.min(Duration::from_millis(250)))
                .unwrap()
                .0;
        }
    }
}

fn valid_initial_spawn(location: PlayerLocation) -> bool {
    game::allowed(location.pos) && location.rotation.into_iter().all(f32::is_finite)
}

impl Mounted {
    fn save(&self, primary_time: &time::Time, pearls: PearlSave) -> io::Result<()> {
        let world = &self.world;
        let time = world.time.as_ref().unwrap_or(primary_time);
        let local_time = if world.dimension_key() != BuiltinDimension::Overworld.id() && world.time.is_some()
        {
            time.save().and_then(|()| {
                world
                    .difficulty
                    .as_ref()
                    .map_or(Ok(()), |level| level.save())
            })
        } else {
            Ok(())
        };
        local_time
            .and(world.border.save(time.game_time()))
            .and(world.save_spawn())
            .and(world.save_persistent_data())
            .and(world.save_forced_chunks())
            .and(world.save_ground_and_chunks(pearls))
    }
}

impl Worlds {
    pub(super) fn reload_canvas(&self, clock: &time::Time) -> io::Result<()> {
        // Reload commands may arrive concurrently from different owners. Resolve
        // all patches first so a bad patch leaves all running levels intact.
        static RELOAD: Mutex<()> = Mutex::new(());
        let _reload = RELOAD.lock().unwrap();
        let config = crate::config::CanvasConfig::load(&self.config_root)?;
        let server = &config.server;
        let active: Vec<_> = self.active_levels().collect();
        let mut updates = Vec::with_capacity(active.len());
        for level in &active {
            let patch = config.for_dimension(&level.directory)?;
            let mut next = level.settings.clone();
            next.apply_world(&patch);
            next.guard_severity = server.region_scheduler.guard_severity;
            next.vanilla_fixes = server.vanilla_fixes.clone();
            next.mc30391 = next.vanilla_fixes.mc30391;
            next.mc136249 = next.vanilla_fixes.mc136249;
            next.mc227337 = next.vanilla_fixes.mc227337;
            next.prevent_excessive_velocity_move_out_of_region = server
                .region_scheduler
                .prevent_excessive_velocity_move_out_of_region;
            next.mc245394 = next.vanilla_fixes.mc245394;
            next.drop_settings.mc206922 = next.vanilla_fixes.mc206922;
            next.autosave_players = server.autosave.autosave_players;
            next.enchant_command = server.enchant_command.clone();
            next.disable_chat_verification_order = server.chat.disable_chat_verification_order;
            next.disable_locator_bar_in_all_worlds = server.disable_locator_bar_in_all_worlds;
            next.strip_lore_from_entity_items = server.networking.strip_lore_from_entity_items;
            next.filter_velocity_packet = server.networking.filter_velocity_packet;
            next.flush_location_while_knockback = server.networking.flush_location_while_knockback;
            next.display_world_load_screen_for_cross_region_transfers =
                server.display_world_load_screen_for_cross_region_transfers;
            next.blacklist_non_player_entities_from_entering_nether_portals =
                server.blacklist_non_player_entities_from_entering_nether_portals;
            next.blacklist_non_player_entities_from_entering_end_portals =
                server.blacklist_non_player_entities_from_entering_end_portals;
            next.blacklist_non_player_entities_from_entering_gateway_portals =
                server.blacklist_non_player_entities_from_entering_gateway_portals;
            updates.push(next);
        }
        for (level, next) in active.into_iter().zip(updates) {
            level
                .world
                .time
                .as_ref()
                .unwrap_or(clock)
                .configure_sleep(next.sleeping.clone(), next.clock_time_skip_events.clone());
            level.world.reload_settings(next);
        }
        Ok(())
    }

    pub fn primary(&self) -> &Arc<World> {
        &self.levels[0].world
    }

    #[cfg(test)]
    pub fn claim(&self, uuid: [u8; 16]) -> Option<Claim<'_>> {
        let mut owners = self.logins.owners.lock().unwrap();
        if owners.iter().any(|owner| owner.uuid == uuid) {
            return None;
        }
        owners.push(LoginOwner {
            uuid,
            name: String::new(),
            socket: None,
            slot: None,
            counted: None,
            closed: false,
        });
        Some(Claim(&self.logins, uuid))
    }

    pub(super) fn pending_join(
        &self,
        profile: &Profile,
        socket: TcpStream,
        roster: &Roster,
    ) -> Option<Claim<'_>> {
        self.logins.acquire(profile, socket, roster, Duration::from_secs(30))
    }

    pub fn for_player(&self, data: Option<&PlayerData>) -> io::Result<Option<&Mounted>> {
        // The selected default applies only to new profiles.
        let Some(data) = data else {
            return Ok(self.get_by_key(&self.primary().spawn_source_key().0).or_else(|| self.active_levels().next()));
        };
        Ok(self.get_by_key(&data.dimension_key()))
    }

    pub(super) fn initial_spawn<'a>(
        &'a self,
        origin: &'a Mounted,
        slot: &Slot,
        saved: Option<&PlayerData>,
        registry: &RegistrySnapshot,
        select: &InitialSpawnEvents,
    ) -> io::Result<(&'a Mounted, Option<Pose>)> {
        let original = match saved {
            Some(data) => Pose {
                pos: game::saved_entity_position(data.pose.pos),
                rotation: data.pose.rotation,
                grounded: data.pose.grounded,
            },
            None => origin.world.player_spawn(registry)?,
        };
        let unchanged = (origin, saved.is_none().then_some(original));
        let Some((dimension, location)) =
            select(slot.id, origin.world.dimension(), original.into(), saved.is_none())
        else {
            return Ok(unchanged);
        };
        if !valid_initial_spawn(location) {
            return Ok(unchanged);
        }
        let Some(target) = self.get(dimension) else {
            return Ok(unchanged);
        };
        if std::ptr::eq(origin, target) && location == PlayerLocation::from(original) {
            return Ok(unchanged);
        }
        let pose = Pose {
            pos: location.pos,
            rotation: location.rotation,
            grounded: false,
        };
        if !std::ptr::eq(origin, target) {
            let detached = slot.detach_for_respawn(&origin.world.live)?;
            slot.handoff(&detached, &target.world, pose)?;
        }
        Ok((target, Some(pose)))
    }

    pub fn get(&self, id: BuiltinDimension) -> Option<&Mounted> {
        self.get_by_key(id.id())
    }

    pub(super) fn get_by_key(&self, key: &str) -> Option<&Mounted> {
        self.active_levels()
            .find(|level| level.world.matches_dimension_key(key))
    }

    pub fn active_levels(&self) -> impl Iterator<Item = &Mounted> {
        self.levels
            .iter()
            .filter(|level| level.world.mount.is_active())
    }

    pub(super) fn executors(
        &self,
    ) -> impl Iterator<Item = std::sync::MutexGuard<'_, Option<Executor>>> {
        self.executors
            .iter()
            .map(|executor| executor.lock().unwrap())
    }

    pub fn open(
        (primary, executor): (World, Executor),
        root: &Path,
        config_root: &Path,
        registry: &Arc<RegistrySnapshot>,
        settings: &PlaySettings,
        roster: &Roster,
        properties: Option<&ServerProperties>,
    ) -> io::Result<Arc<Self>> {
        let packs = Arc::new(DataPackWorldgen::from_overlay(
            &primary.access().datapacks(),
            registry,
        )?);
        let java_seed = primary.in_place_java().then(|| primary.seed()).flatten();
        let custom = if let Some(seed) = settings.terrain_seed.or(java_seed) {
            Dimensions::open(root, &packs, seed, registry)?
        } else {
            Dimensions::default()
        };
        let mut executors = vec![executor];
        let mut pending = Vec::with_capacity(3 + custom.0.len());
        // Only dedicated saves opt into the additional built-in slots.
        let builtin_props = properties.filter(|_| settings.terrain_seed.is_some() || primary.copied());
        if builtin_props.is_some() || !custom.0.is_empty() {
            let base = crate::config::CanvasConfig::load(config_root)?;
            let [nether, end] = if builtin_props.is_some() {
                base.enabled_dimensions(config_root)?
            } else {
                [false; 2]
            };
            let mut children = Vec::new();
            for (id, preset, suffix, enabled) in [
                (
                    BuiltinDimension::Nether,
                    BiomePreset::Nether,
                    "_nether",
                    nether,
                ),
                (BuiltinDimension::End, BiomePreset::End, "_the_end", end),
            ] {
                let Some(props) = builtin_props.filter(|_| enabled) else {
                    continue;
                };
                let (world, executor, directory) = if let Some(seed) = settings.terrain_seed {
                    let (world, executor) = World::open_dimension(
                        root,
                        settings,
                        Generator::load(registry.clone(), preset, seed)?
                            .with_datapack_overrides(&packs)?,
                        props.generate_structures,
                    )?;
                    (
                        world,
                        executor,
                        crate::level::dimension_path(root, id.id())?,
                    )
                } else if primary.in_place_java() {
                    let Some(level) = primary.open_java_dimension(settings, id)? else {
                        continue;
                    };
                    level
                } else {
                    let Some((world, executor)) = primary.open_copied_dimension(settings, id)? else {
                        continue;
                    };
                    (
                        world,
                        executor,
                        crate::level::dimension_path(root.join("world"), id.id())?,
                    )
                };
                children.push((world, executor, directory, format!("{}{suffix}", props.level_name)));
            }
            let structures = properties.is_none_or(|props| props.generate_structures);
            for (key, (directory, custom)) in &custom.0 {
                if registry.id("minecraft:dimension_type", &custom.dimension_type_key).is_none() {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, format!("missing dimension type for {key}")));
                }
                let generator = Generator::mount_custom(custom.clone(), structures)?;
                let (world, executor, directory) = if primary.in_place_java() {
                    primary.open_java_custom_dimension(settings, key, generator, registry)?
                } else {
                    let (world, executor) =
                        World::open_dimension(root, settings, generator, structures)?;
                    (world, executor, directory.clone())
                };
                children.push((world, executor, directory, key.clone()));
            }
            for (mut world, executor, directory, name) in children {
                let mut child = settings.clone();
                let id = world.dimension();
                // Resolve the patch from the common base, independently of
                // any canvas-patch.yml on the Overworld.
                let config = base.for_dimension(&directory)?;
                child.apply_world(&config);
                let inherited = crate::drops::DropSettings {
                    explosion_immune: child.drop_settings.explosion_immune,
                    lightning_immune: child.drop_settings.lightning_immune,
                    mc206922: child.drop_settings.mc206922,
                    death_velocity_factor: child.drop_settings.death_velocity_factor,
                    always_wait_for_merge: child.drop_settings.always_wait_for_merge,
                    ..Default::default()
                }
                .for_level(
                    config_root,
                    &directory,
                    world.dimension_key(),
                    &name,
                )?;
                child.drop_settings = inherited.drops;
                child.map_settings = inherited.maps;
                child.portal_settings = inherited.portals;
                child.tracking = inherited.tracking;
                child.thunder_chance = inherited.thunder_chance;
                child.baby_zombie_movement_modifier = inherited.baby_zombie_movement_modifier;
                child.wandering_trader = inherited.wandering_trader;
                child.hanging_tick_frequency = inherited.hanging_tick_frequency;
                child.zombie_villager_infection_chance = inherited.zombie_villager_infection_chance;
                child.zombie_aggressive_towards_villager =
                    inherited.zombie_aggressive_towards_villager;
                child.enable_zombie_pigmen_portal_spawns =
                    inherited.enable_zombie_pigmen_portal_spawns;
                child.nerf_pigmen_from_nether_portals = inherited.nerf_pigmen_from_nether_portals;
                child.mob_spawn_range = inherited.mob_spawn_range;
                child.monster_spawn_max_light_level = inherited.monster_spawn_max_light_level;
                child.disable_chest_cat_detection = inherited.disable_chest_cat_detection;
                child.hopper_settings = inherited.hoppers;
                child.tnt_settings = inherited.tnt;
                child.disable_creeper_lingering_effect = inherited.disable_creeper_lingering_effect;
                child.zombies_target_turtle_eggs = inherited.zombies_target_turtle_eggs;
                child.piglins_guard_chests = inherited.piglins_guard_chests;
                child.parrots_are_unaffected_by_player_movement =
                    inherited.parrots_are_unaffected_by_player_movement;
                child.phantoms = inherited.phantoms;
                world.disable_end_credits = inherited.disable_end_credits;
                child.drop_settings.min_y = world.build_range().start;
                child.orb_settings.min_y = child.drop_settings.min_y;
                world.players = primary.players.clone();
                world.shared_time = primary.shared_time;
                let store = if world.copied() && !world.in_place_java() {
                    root
                } else {
                    &directory
                };
                world.time = Some(
                    primary
                        .time
                        .as_ref()
                        .ok_or_else(|| invalid("primary world clock unavailable"))?
                        .mount(store, registry, &world, &child)?,
                );
                world.maps = primary.maps.clone();
                world.carriers = primary.carriers.clone();
                world.loom = primary.loom.clone();
                world.difficulty = Some(Arc::new(crate::difficulty::SavedDifficulty::open_level(
                    store,
                    id,
                    world.difficulty(settings.difficulty),
                    world.java_hardcore().unwrap_or_else(|| properties.is_some_and(|p| p.hardcore)),
                )?));
                world.share_compass(&primary);
                world.share_random_sequences(&primary);
                world.effects.attach(roster.entities_in(&world))?;
                pending.push((world, child, directory));
                executors.push(executor);
            }
        }
        let minecart_improvements = primary.minecart_experiment();
        let default_mode = primary.default_mode.clone();
        pending.insert(0, (primary, settings.clone(), root.to_owned()));
        let keys: Arc<[_]> = pending
            .iter()
            .filter_map(|(world, _, _)| world.builtin_dimension())
            .collect();
        let mut levels = Vec::with_capacity(pending.len());
        for (mut world, settings, directory) in pending {
            world.anti_xray =
                settings.anti_xray_for_world(&directory, world.dimension(), registry)?;
            world.levels = keys.clone();
            world.default_mode = default_mode.clone();
            world.configure_distances(properties)?;
            world.spawn_limits = Some(Arc::new(super::limits::WorldLimits::new(
                roster.limits.clone(),
            )));
            let store = if world.copied() && !world.in_place_java() {
                root
            } else {
                directory.as_path()
            };
            let gameplay = crate::config::GameplaySettings::load(
                settings.paper.as_deref(),
                &directory,
                world.dimension(),
            )?;
            world.configure_gameplay(gameplay);
            world.install_play(&settings, registry, store)?;
            world.install_minecart_rules(minecart_improvements);
            world.install_mobs(
                store,
                registry.clone(),
                roster.entities_in(&world),
                &settings,
                properties.is_some(),
            )?;
            world.ensure_paper_uid()?;
            let world = Arc::new(world);
            world.weak.set(Arc::downgrade(&world)).unwrap();
            world.bind_projectile_gateways();
            world.bind_simulation();
            levels.push(Mounted {
                world,
                settings,
                directory,
            });
        }
        let pearls = pearls::Pearls::open(&levels)?;
        for level in &levels {
            level.world.adjust_initial_compass()?;
            level.world.load_forced_chunks()?;
        }
        let transfers = transfer::Worker::start(&levels, &roster.checkpoints)?;
        Ok(Arc::new(Self {
            custom,
            config_root: config_root.to_owned(),
            transfers,
            pearls: Mutex::new(pearls),
            levels,
            executors: executors
                .into_iter()
                .map(|executor| Mutex::new(Some(executor)))
                .collect(),
            unloads: Mutex::default(),
            logins: LoginClaims::default(),
            command_storage: command_storage::Storage::default(),
        }))
    }

    pub(super) fn save_canvas_pearls(&self) -> io::Result<()> {
        if let Some(data) = self.pearls.lock().unwrap().as_mut() {
            data.save(&self.levels)?;
        }
        Ok(())
    }

    pub fn stop_transfers(&self) -> io::Result<()> {
        self.transfers
            .as_ref()
            .map_or(Ok(()), transfer::Worker::stop)
    }

    // Save the shared state once. Attempt every dimension even when an
    // earlier flush failed so a fault in one region file can't skip the rest.
    pub fn save(&self, time: &time::Time, pearls: PearlSave) -> io::Result<()> {
        let primary = self.primary();
        // Time::save takes a coherent snapshot under the clock mutex.
        let mut result = time
            .save()
            .and(
                primary
                    .difficulty
                    .as_ref()
                    .map_or(Ok(()), |level| level.save()),
            )
            .and(primary.save_maps());
        for level in self.active_levels() {
            result = result.and(level.save(time, pearls));
        }
        if pearls != PearlSave::KeepPrevious {
            result = result.and_then(|()| self.save_canvas_pearls());
        }
        result
    }

    pub(super) fn notify_world_save(&self) {
        for level in self.active_levels() {
            level.world.notify_saved();
        }
    }

    pub fn flush_directories(&self) -> io::Result<()> {
        for entry in self.active_levels() {
            if entry.world.in_place_java() {
                entry.world.flush_java_directories()?;
                continue;
            }
            let directory = &entry.directory;
            if entry.world.builtin_dimension() == Some(BuiltinDimension::Overworld) {
                for path in [directory.join("data"), directory.join("players")] {
                    crate::level::check_directory(&path)?;
                    std::fs::File::open(path)?.sync_all()?;
                }
            } else {
                let region = directory.join("region");
                crate::level::check_directory(&region)?;
                std::fs::File::open(region)?.sync_all()?;
            }
            crate::level::check_directory(directory)?;
            std::fs::File::open(directory)?.sync_all()?;
        }
        Ok(())
    }
}

impl World {
    fn install_play(
        &mut self,
        settings: &PlaySettings,
        registry: &Arc<RegistrySnapshot>,
        directory: &Path,
    ) -> io::Result<()> {
        self.trading = settings.trading.clone();
        self.combat = settings.combat.clone();
        self.visuals = settings.visuals.clone();
        self.barrel_rows = settings.purpur_containers.barrel_rows as u8;
        self.disable_chest_cat_detection = settings.disable_chest_cat_detection;
        self.chests_can_open_with_full_block_above = settings.chests_can_open_with_full_block_above;
        self.install_placement_events(settings.block_events.clone());
        self.break_events = settings.break_events.clone();
        self.block_drop_events = settings.block_drop_events.clone();
        self.block_multi_place_events = settings.block_multi_place_events.clone();
        self.crystal_place_events = settings.crystal_place_events.clone();
        self.boat_place_events = settings.boat_place_events.clone();
        self.item_frame_events = settings.item_frame_events.clone();
        self.bucket_events = settings.bucket_events.clone();
        self.sign_change_events = settings.sign_change_events.clone();
        self.portal_create_events = settings.portal_create_events.clone();
        self.structures_locate_events = settings.structures_locate_events.clone();
        self.dragon_egg_form_events = settings.dragon_egg_form_events.clone();
        self.lectern_events = settings.lectern_events.clone();
        self.lectern_insert_events = settings.lectern_insert_events.clone();
        self.block_interact_events = settings.block_interact_events.clone();
        self.pick_events = settings.pick_events.clone();
        self.shear_block_events = settings.shear_block_events.clone();
        self.love_events = settings.love_events.clone();
        self.ride_events = settings.ride_events.clone();
        self.map_filled_events = settings.map_filled_events.clone();
        self.cauldron_events = settings.cauldron_events.clone();
        self.registry = Some(registry.clone());
        self.loot = settings.loot.clone();
        self.recipes = settings.recipes.clone();
        self.map_colors = settings.map_colors.clone();
        self.map_settings = settings.map_settings;
        self.portal_settings = settings.portal_settings;
        self.grindstones = settings.grindstones.clone();
        self.smithing = settings.smithing.clone();
        self.stonecutters = settings.stonecutters.clone();
        self.anvils = settings.anvils.clone();
        self.enchant_command = settings.enchant_command.clone();
        self.enchanting = settings.enchanting.clone();
        self.install_chest_enchantments(registry)?;
        self.full_chiseled_bookshelves = settings.full_chiseled_bookshelves;
        self.difficulty_events = settings.difficulty_events.clone();
        self.install_ground(
            directory,
            registry.clone(),
            settings.drop_settings,
            settings.orb_settings,
        )?;
        if let Some(tables) = &settings.brewing {
            self.install_brewing(tables.clone());
        }
        if let Some(tables) = &settings.furnaces {
            self.install_cooking(tables.clone());
        }
        self.install_circuit(
            settings.disable_signals,
            settings.max_chained_neighbor_updates,
            settings.redstone_events.clone(),
        );
        self.install_block_physics(settings.block_physics_events.clone());
        self.install_dragon_fireball_events(settings.dragon_fireball_events.clone());
        if let Some(tables) = &settings.fluids {
            self.install_fluids_with_forms(tables.clone(), settings.form_events.clone());
        }
        Ok(())
    }
}

impl LocalServer {
    pub fn custom_dimensions(&self) -> impl Iterator<Item = (&str, &Path, &CustomGenerator)> {
        self.worlds.custom.custom_dimensions()
    }

    /// The ordered built-in dimensions.
    pub fn dimensions(&self) -> &[BuiltinDimension] {
        self.world.login_dimensions()
    }

    pub fn dimension_keys(&self) -> impl Iterator<Item = &str> {
        self.worlds
            .active_levels()
            .map(|level| level.world.dimension_key())
    }

    pub fn dimension_access(&self, id: BuiltinDimension) -> Option<WorldAccess> {
        self.dimension_access_by_key(id.id())
    }

    pub fn dimension_access_by_key(&self, key: &str) -> Option<WorldAccess> {
        Some(self.worlds.get_by_key(key)?.world.access())
    }
}

#[cfg(test)]
#[test]
fn custom_dimension_paths_preserve_nested_names_and_reject_traversal() {
    let root = Path::new("world");
    assert_eq!(
        dimension_storage_dir(root, "demo:sky_islands").unwrap(),
        root.join("dimensions/demo/sky_islands")
    );
    assert_eq!(
        dimension_storage_dir(root, "demo:outer/sky").unwrap(),
        root.join("dimensions/demo/outer/sky")
    );
    for name in ["../demo:outer", "demo:../sky", "demo:/sky", "demo:a//b"] {
        assert!(dimension_storage_dir(root, name).is_err())
    }
}

#[test]
#[ignore = "requires the terrain and registry snapshots"]
fn unexplored_java_dimensions_follow_saved_stems_and_server_settings() -> io::Result<()> {
    use crate::level::{Dimension, SessionLock};
    use crate::nbt;
    use BuiltinDimension::{End, Nether, Overworld};
    use std::fs;

    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let world = root.join("existing");
    fs::create_dir(&world)?;
    crate::play::world::tests::java_world(&world);
    let layout = |id: BuiltinDimension| Dimension {
        id: id.id().into(),
        path: dimension_storage_dir(&world, id.id()).unwrap(),
    };
    let path = layout(Overworld).world_gen_settings_path();
    fs::create_dir_all(path.parent().unwrap())?;
    let mut settings = nbt::snbt::compound(
        r#"{data:{seed:4321L,generate_structures:0b,dimensions:{
        overworld:{type:overworld,generator:{type:noise,settings:overworld,biome_source:{type:multi_noise,preset:overworld}}},
        the_nether:{type:the_nether,generator:{type:noise,settings:nether,biome_source:{type:multi_noise,preset:nether}}},
        the_end:{type:the_end,generator:{type:noise,settings:end,biome_source:{type:the_end}}}
    }}}"#,
    )?;
    settings.insert("DataVersion", nbt::Tag::Int(crate::chunk::DATA_VERSION));
    fs::write(path, nbt::encode_gzip_save(&settings)?)?;
    let properties = ServerProperties::from_bytes(
        b"level-name=existing\nonline-mode=false\nserver-port=0\nserver-ip=127.0.0.1\n",
    )?;
    let registry = Arc::new(RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?);
    let boot = || {
        LocalServer::with_properties(
            DedicatedWorld::resolve(root, &properties)?,
            registry.clone(),
            PlaySettings::default(),
        )
    };
    fs::create_dir_all(root.join("config"))?;
    for enabled in [false, true, true] {
        fs::write(
            root.join("config/paper-global.yml"),
            format!("misc:\n  enable-nether: {enabled}\n"),
        )?;
        fs::write(
            root.join("bukkit.yml"),
            format!("settings:\n  allow-end: {enabled}\n"),
        )?;
        let server = boot()?;
        assert!(SessionLock::is_locked(&world)?);
        for (id, spawn) in [(Nether, [0, 64, 0]), (End, [100, 49, 0])] {
            assert_eq!(server.dimensions().contains(&id), enabled);
            assert_eq!(server.dimension_access(id).is_some(), enabled);
            let child = layout(id);
            assert_eq!(child.path.exists(), enabled);
            if enabled {
                let mounted = server.worlds.get(id).unwrap();
                assert_eq!(mounted.world.seed(), Some(4321));
                assert_eq!(child.level_overrides()?.unwrap().spawn.pos, spawn);
                let (view, _) = mounted.world.watch(ChunkPos::new(0, 0))?;
                assert!(view.block([0, 64, 0]).is_some());
            }
        }
        server.shutdown()?;
        assert!(!SessionLock::is_locked(&world)?);
    }
    Ok(())
}

#[test]
fn duplicate_name_waits_for_profile_save_and_claim_release() -> io::Result<()> {
    use crate::player_data::PlayerPose;
    use std::sync::mpsc;

    let directory = tempfile::tempdir()?;
    let (world, executor) = World::open(directory.path(), TickRate::default())?;
    let roster = Roster::default();
    let claims = LoginClaims::default();
    let old = Profile {
        id: [1; 16],
        name: "Alex".into(),
        properties: Vec::new(),
    };
    let replacement = Profile {
        id: [2; 16],
        name: "ALEX".into(),
        properties: Vec::new(),
    };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let first = TcpStream::connect(listener.local_addr()?)?;
    let (old_socket, _) = listener.accept()?;
    let next = TcpStream::connect(listener.local_addr()?)?;
    let (new_socket, _) = listener.accept()?;
    let owner = claims
        .acquire(&old, old_socket, &roster, Duration::from_secs(5))
        .unwrap();
    let slot = roster.reserve(&world, &old)?.unwrap();
    assert!(owner.complete_configuration(&roster, slot.id, &[]).is_none());
    assert!(roster.login_denial(&replacement).is_none());

    std::thread::scope(|scope| -> io::Result<()> {
        let (send, ready) = mpsc::channel();
        let claims = &claims;
        let roster = &roster;
        let world = &world;
        let old_id = old.id;
        scope.spawn(move || {
            let claim = claims
                .acquire(&replacement, new_socket, roster, Duration::from_secs(5))
                .unwrap();
            let saved = world.players.load(old_id).unwrap().unwrap();
            send.send(saved.pose.pos).unwrap();
            drop(claim);
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        while slot.kick_message().is_none() {
            assert!(Instant::now() < deadline, "duplicate connection did not request a kick");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(slot.kick_message().unwrap().cause, "DUPLICATE_LOGIN");
        let final_pos = [126., 65., -70.];
        let data = PlayerData::new_creative(
            &old.name,
            old.id,
            PlayerPose {
                pos: final_pos,
                ..Default::default()
            },
        )?;
        world.players.save(&data)?;
        drop(slot);
        assert!(matches!(
            ready.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        drop(owner);
        assert_eq!(ready.recv_timeout(Duration::from_secs(3)).unwrap(), final_pos);
        Ok(())
    })?;
    drop((first, next));
    executor.shutdown().unwrap();
    Ok(())
}
