use super::*;
use crate::player_data::{PlayerData, PlayerPose, PlayerStore};

impl From<Pose> for PlayerPose {
    fn from(pose: Pose) -> Self {
        Self {
            pos: pose.pos,
            rotation: pose.rotation,
            grounded: pose.grounded,
        }
    }
}

impl Player {
    // RaidOmenMobEffect applies on its final tick, before any hidden layer
    // can return. It clears the origin even if no raid starts. Explicit
    // removal and spectator expiry both keep the saved position.
    pub(super) fn consume_raid_omen(&mut self) -> bool {
        if self.life.raid_omen_position.is_none() || self.abilities.mode == GameMode::Spectator {
            return false;
        }
        let Some(effect) = self.life.effects.get(crate::effects::Kind::RaidOmen) else {
            return false;
        };
        // MobEffectInstance.tickServer uses tickCount for infinite effects.
        let duration = effect.current().duration;
        if duration == 1 || (duration == -1 && self.life.age == 1) {
            self.life.raid_omen_position = None;
            return true;
        }
        false
    }

    #[cfg(test)]
    pub(super) fn load(
        world: &World,
        profile: &Profile,
        settings: &PlaySettings,
        registry: &RegistrySnapshot,
    ) -> io::Result<(Self, PlayerData)> {
        Self::load_from(
            world,
            profile,
            settings,
            registry,
            world
                .players
                .load_login(profile.id, &profile.name, settings.verifier.is_some())?,
            None,
        )
    }

    pub(super) fn load_from(
        world: &World,
        profile: &Profile,
        settings: &PlaySettings,
        registry: &RegistrySnapshot,
        saved: Option<PlayerData>,
        initial_pose: Option<Pose>,
    ) -> io::Result<(Self, PlayerData)> {
        let default_mode = *world.default_mode.lock().unwrap();
        let mut data = match saved {
            Some(data) => data,
            None => {
                let spawn = match initial_pose {
                    Some(pose) => pose,
                    None => world.player_spawn(registry)?,
                };
                let mut data = PlayerData::new_creative(&profile.name, profile.id, spawn.into())?;
                data.set_dimension_key(world.dimension_key())?;
                data.set_abilities(PlayerAbilities::new(default_mode))?;
                data
            }
        };
        let migrating = data.uuid != profile.id && settings.verifier.is_some();
        if migrating {
            data.rebind_login(profile.id, &profile.name)?;
        }
        data.check_import_login(
            world.copied(),
            settings.verifier.is_some(),
            &profile.name,
            registry,
        )?;
        if data.uuid != profile.id
            || (initial_pose.is_none() && data.dimension_key() != world.dimension_key())
        {
            return Err(invalid(
                "saved player is incompatible with this login or world",
            ));
        }
        if data
            .hotbar
            .iter()
            .chain(&data.storage)
            .chain(&data.armor)
            .chain([&data.offhand])
            .chain(&data.hidden_equipment)
            .flatten()
            .any(|item| !crate::menu::supported_with_registry(item, registry))
        {
            return Err(invalid("saved player requires component-aware inventory"));
        }
        data.set_name(&profile.name)?;
        if let Some(pose) = initial_pose {
            data.set_dimension_key(world.dimension_key())?;
            data.set_pose(pose.into())?;
        }
        let pose = initial_pose.unwrap_or_else(|| Pose {
            pos: saved_entity_position(data.pose.pos),
            rotation: data.pose.rotation,
            grounded: data.pose.grounded,
        });
        let mut abilities = data.abilities()?;
        if settings.force_mode && !(world.hardcore() && abilities.mode == GameMode::Spectator) {
            abilities.change_mode(default_mode, pose.grounded);
        }
        // A disconnect on the death screen is not a respawn request.
        // Retain the death location and health through the next login.
        let state = data.vitals()?;
        let exposure = data.exposure()?;
        let mut effects = data.profile_effects()?;
        let attributes = data.attributes()?;
        attributes.cap_absorption(&mut effects);
        let mut experience = data.experience()?;
        let mut seed = [0; 8];
        getrandom::fill(&mut seed).map_err(io::Error::other)?;
        let mut random = crate::random::XoroshiroRandomSource::new(i64::from_ne_bytes(seed));
        if experience.seed == 0 {
            experience.initialize_seed(&mut random);
        }
        let mut player = Self {
            stats: statistics::Statistics::load(&world.players, profile, settings, registry),
            random,
            experience,
            persistent_data: Arc::new(std::sync::Mutex::new(data.persistent_data())),
            scoreboard_tags: Arc::new(std::sync::Mutex::new(crate::auxiliary::EntityTags::read(
                data.as_nbt(),
            ))),
            waypoint: data.waypoint(),
            post_effects: data.post_effects(),
            bars: data.region_bars()?,
            shoulders: shoulders::Shoulders::load(&data),
            attributes,
            warden: Arc::new(std::sync::Mutex::new(data.warden_tracker()?)),
            advancements: advancements::Progress::load(&world.players, profile, &data, settings),
            recipe_book: if world
                .recipes
                .as_ref()
                .is_some_and(|book| !book.displays().is_empty())
                || world
                    .furnaces()
                    .is_some_and(|tables| !tables.displays().is_empty())
            {
                data.recipe_book()
                    .map(|state| recipe_book::LiveBook::new(world, state))
            } else {
                None
            },
            life: life::Life {
                glowing_tag: data.glowing_tag()?,
                invulnerable: data.permanently_invulnerable(),
                raid_omen_position: data.raid_omen_position()?,
                portal_cooldown: data.portal_cooldown(),
                end_credits: life::end::Credits::new(data.seen_credits()),
                effects,
                state,
                exposure,
                previous_death: data.last_death()?,
                last_hurt_by_player: data.last_hurt_by_player()?,
                last_hurt_by_mob: data.last_hurt_by_mob()?,
                respawn: data.respawn_config()?,
                // ServerPlayer clears the sleeping pose on login without
                // moving the player or attempting to modify the saved bed.
                sleep_ticks: data.sleep_ticks()?,
                respawn_experience: data.respawn_experience()?,
                ..Default::default()
            },
            abilities,
            pose,
            confirmed_dimension: world.dimension_key().to_owned(),
            disable_player_saving: settings.statistics.disable_player_saving,
            selected: data.selected,
            hidden_equipment: data.hidden_equipment.clone(),
            inventory: std::array::from_fn(|i| data.inventory(i).unwrap().clone()),
            ender: containers::EnderChest::load(&data, &settings.purpur_containers)?,
            ..Self::default()
        };
        player.life.state.health = player.life.state.health.min(player.max_health());
        player.cap_equipped_absorption();
        player.attack.smash_particles = data.smash_particles();
        player.attack.impulse.load(&data)?;
        if data.fall_flying() {
            // PlayerList's initial connection.teleport uses Vec3.ZERO
            // regardless of the incoming entity Motion.
            player.restore_glide([0.; 3]);
        }
        if migrating && !player.disable_player_saving {
            world.players.migrate_login(&data)?;
        }
        Ok((player, data))
    }

    pub(super) fn save(
        &self,
        store: &PlayerStore,
        data: &mut PlayerData,
        registry: &RegistrySnapshot,
    ) -> io::Result<()> {
        let Some(confirmed) = self.confirmed else {
            return Ok(());
        };
        // The owner has already committed sleep even if the corresponding
        // position packet awaits acknowledgement. Keep unrelated teleports
        // at the last confirmed pose.
        let head = self.sleeping_pos();
        let pose = if head.is_some() { self.pose } else { confirmed };
        let profile = if self.disable_player_saving {
            Ok(())
        } else {
            (|| {
                let permanent = self.life.transient_modifiers.permanent(&self.attributes);
                self.write_profile(data, pose, &self.confirmed_dimension, &permanent)?;
                data.filter_native_mount()?;
                for (i, slot) in self.settled_inventory(registry)?.into_iter().enumerate() {
                    data.set_stack(i, slot)?;
                }
                store.save(data)
            })()
        };
        self.save_progress(store, data.uuid);
        profile
    }

    pub(super) fn save_progress(&self, store: &PlayerStore, uuid: [u8; 16]) {
        self.stats.save(store, uuid);
        if let Some(progress) = &self.advancements {
            progress.save(store, uuid);
        }
    }

    fn write_profile(
        &self,
        data: &mut PlayerData,
        pose: Pose,
        dimension: &str,
        attributes: &crate::attributes::Attributes,
    ) -> io::Result<()> {
        data.set_pose(pose.into())?;
        data.set_dimension_key(dimension)?;
        if !data.is_imported() {
            data.set_sleep(self.life.sleep_ticks, self.sleeping_pos())?;
        }
        data.set_abilities(self.abilities)?;
        // Health must be validated against the current effects.
        data.set_profile_effects(&self.life.effects)?;
        data.set_attributes(attributes);
        // A transient health boost can leave live health above the saved cap.
        let mut vitals = self.life.state;
        vitals.health = vitals
            .health
            .min(attributes.max_health(20., &self.life.effects));
        data.set_vitals(vitals)?;
        data.set_permanently_invulnerable(self.life.invulnerable);
        data.set_last_hurt_by_player(self.life.last_hurt_by_player)?;
        data.set_last_hurt_by_mob(self.life.last_hurt_by_mob);
        data.set_exposure(self.life.exposure)?;
        data.set_glowing_tag(self.life.glowing_tag);
        data.set_glide_motion((self.gliding() && !self.dead()).then(|| self.glide_motion()));
        data.set_raid_omen_position(self.life.raid_omen_position)?;
        data.set_portal_cooldown(self.life.portal_cooldown);
        data.set_seen_credits(self.life.end_credits.seen);
        if let Some(progress) = &self.advancements {
            progress.save_entry(data);
        }
        data.set_persistent_data(&self.persistent_data.lock().unwrap());
        data.set_entity_tags(&self.scoreboard_tags.lock().unwrap());
        data.set_displays(&self.waypoint, &self.post_effects);
        data.set_experience(self.experience)?;
        data.set_region_bars(self.bars)?;
        self.shoulders.save(data);
        data.set_warden_tracker(*self.warden.lock().unwrap())?;
        if let Some(state) = &self.recipe_book {
            data.set_recipe_book(&state.state.lock().unwrap().saved);
        }
        data.set_smash_particles(self.attack.smash_particles);
        self.attack.impulse.save(data);
        data.set_respawn_config(self.life.respawn.as_ref())?;
        data.set_respawn_experience(self.life.respawn_experience)?;
        if let Some((dim, pos)) = &self.life.previous_death {
            data.set_last_death(dim, *pos)?;
        }
        data.set_selected(self.selected)?;
        data.set_hidden_equipment(&self.hidden_equipment)?;
        self.ender.save(data)?;
        Ok(())
    }

    /// NbtPredicate reads the live player. It must not settle the cursor
    /// or write their save file as a side effect of an operator query.
    pub(super) fn data_snapshot(&self, session: &Session<'_>) -> io::Result<crate::nbt::Compound> {
        let mut data = PlayerData::new_creative(
            &session.slot.name,
            session.slot.profile_id,
            self.pose.into(),
        )?;
        self.write_profile(
            &mut data,
            self.pose,
            session.world.dimension_key(),
            &self.attributes,
        )?;
        for (i, slot) in self.inventory.iter().cloned().enumerate() {
            data.set_stack(i, slot)?;
        }
        let mut fields = data.into_nbt();
        fields.remove("DataVersion");
        fields.insert(
            "Motion",
            crate::nbt::Tag::List(
                self.velocity
                    .map(|axis| crate::nbt::Tag::Double(axis.to_bits()))
                    .into(),
            ),
        );
        if let Some(item) = &self.inventory[self.selected] {
            fields.insert("SelectedItem", item.compound(None));
        }
        Ok(fields)
    }
}

#[test]
fn profile_login_preserves_valid_heights_and_clamps_outlying_entity_coordinates() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let registry = crate::registry::terrain_registry(&[]);
    let profile = Profile {
        name: "Traveler".into(),
        id: [5; 16],
        properties: Vec::new(),
    };
    for (pos, expected) in [
        ([5., 513., -7.], [5., 513., -7.]),
        ([5., -2049., -7.], [5., -2049., -7.]),
        (
            [31_000_000., 21_000_000., -31_000_000.],
            [30_000_512., 20_000_000., -30_000_512.],
        ),
        ([5., -21_000_000., -7.], [5., -20_000_000., -7.]),
    ] {
        let saved = PlayerData::new_creative(
            &profile.name,
            profile.id,
            PlayerPose {
                pos,
                ..Default::default()
            },
        )?;
        let (player, _) = Player::load_from(
            &world,
            &profile,
            &PlaySettings::default(),
            &registry,
            Some(saved),
            None,
        )?;
        assert_eq!(player.pose.pos, expected);
    }
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn spigot_player_saving_switch_preserves_profiles_and_allows_statistics() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let config = dir.path().join("spigot.yml");
    std::fs::write(
        &config,
        "players:\n  disable-saving: true\n\
         stats:\n  disable-saving: false\n\
         advancements:\n  disable-saving: false\n",
    )?;
    let statistics = crate::config::StatSettings::load(dir.path())?;
    assert!(statistics.disable_player_saving);
    assert!(!statistics.disable_saving);
    assert!(!statistics.disable_advancement_saving);
    let settings = PlaySettings {
        statistics: Arc::new(statistics),
        ..Default::default()
    };
    let registry = crate::registry::terrain_registry(&[]);
    let profile = Profile {
        name: "Traveler".into(),
        id: [5; 16],
        properties: Vec::new(),
    };
    let saved = PlayerData::new_creative(&profile.name, profile.id, world.spawn().into())?;
    let (mut player, mut data) =
        Player::load_from(&world, &profile, &settings, &registry, Some(saved.clone()), None)?;
    player.pose.pos[1] += 1.;
    player.confirm_pose(&world);
    player.save_plugin_profile(&world.players, &mut data, &registry)?;
    assert!(world.players.load(profile.id)?.is_none());
    assert!(
        world.players.load_stats(profile.id, &profile.name)?.is_some()
    );

    world.players.save(&saved)?;
    let path = crate::player_data::player_path(dir.path(), profile.id);
    let original = std::fs::read(&path)?;
    player.save_plugin_profile(&world.players, &mut data, &registry)?;
    assert_eq!(std::fs::read(&path)?, original);
    assert!(!path.with_extension("dat_old").try_exists()?);

    std::fs::write(
        &config,
        "stats:\n  disable-saving: true\nadvancements:\n  disable-saving: true\n",
    )?;
    let statistics = crate::config::StatSettings::load(dir.path())?;
    assert!(!statistics.disable_player_saving);
    assert!(statistics.disable_saving);
    assert!(statistics.disable_advancement_saving);
    let settings = PlaySettings {
        statistics: Arc::new(statistics),
        ..Default::default()
    };
    let (mut player, mut data) = Player::load(&world, &profile, &settings, &registry)?;
    player.pose.pos[1] += 2.;
    player.confirm_pose(&world);
    player.save_plugin_profile(&world.players, &mut data, &registry)?;
    assert_eq!(
        world.players.load(profile.id)?.unwrap().pose.pos,
        player.pose.pos
    );
    assert_eq!(std::fs::read(path.with_extension("dat_old"))?, original);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn changing_world_clears_only_stale_world_identity() -> io::Result<()> {
    use crate::nbt::Tag;
    let id = [5; 16];
    let mut root = PlayerData::new_creative("Traveler", id, PlayerPose::default())?.into_nbt();
    root.insert("WorldUUIDMost", Tag::Long(11));
    root.insert("WorldUUIDLeast", Tag::Long(12));
    root.insert("world", Tag::String("old".into()));
    root.insert("unrelated", Tag::Int(23));
    let mut data = PlayerData::from_nbt(root.clone(), id)?;
    data.set_dimension(BuiltinDimension::Overworld);
    assert_eq!(data.as_nbt(), &root);
    data.set_dimension(BuiltinDimension::Nether);
    let restored = PlayerData::from_nbt(data.into_nbt(), id)?;
    assert_eq!(restored.builtin_dimension()?, BuiltinDimension::Nether);
    assert_eq!(restored.as_nbt().get("unrelated"), Some(&Tag::Int(23)));
    for key in ["WorldUUIDMost", "WorldUUIDLeast", "world"] {
        assert!(restored.as_nbt().get(key).is_none());
    }
    root.insert("Dimension", Tag::String("custom:the_nether".into()));
    assert!(PlayerData::from_nbt(root, id)?.builtin_dimension().is_err());
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn pending_transfer_preserves_the_confirmed_world_and_pose() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let profile = Profile {
        name: "Traveler".into(),
        id: [5; 16],
        properties: Vec::new(),
    };
    let settings = PlaySettings::default();
    let (mut player, mut data) = Player::load(&world, &profile, &settings, &registry)?;
    let mut origin = player.pose;
    origin.pos = [5., 88., -7.];
    player.confirmed = Some(origin);
    player.confirmed_dimension = BuiltinDimension::Nether.id().to_owned();
    player.life.previous_death = Some(("minecraft:the_end".into(), [-3, 50, 20]));
    player.save(&world.players, &mut data, &registry)?;
    let saved = world.players.load(profile.id)?.unwrap();
    assert_eq!(saved.builtin_dimension()?, BuiltinDimension::Nether);
    assert_eq!(saved.pose.pos, origin.pos);
    assert_eq!(saved.last_death()?, player.life.previous_death);
    assert!(Player::load_from(&world, &profile, &settings, &registry, Some(saved), None).is_err());
    player.confirm_pose(&world);
    player.save(&world.players, &mut data, &registry)?;
    let (restored, _) = Player::load(&world, &profile, &settings, &registry)?;
    assert_eq!(restored.pose, player.pose);
    assert_eq!(restored.life.previous_death, player.life.previous_death);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn portal_cooldown_uses_the_saved_numeric_tag_and_ticks_only_when_positive() -> io::Result<()> {
    use crate::nbt::Tag;
    let id = [3; 16];
    let mut root = PlayerData::new_creative("Portal", id, PlayerPose::default())?.into_nbt();
    for (saved, value, next) in [
        (Tag::Byte(1), 1, 0),
        (Tag::Short(300), 300, 299),
        (Tag::Int(-17), -17, -17),
        (Tag::Long(0x1_0000_0002), 2, 1),
        (Tag::Double((-0.5f64).to_bits()), -1, -1),
        (Tag::Float(8.75f32.to_bits()), 8, 7),
        (Tag::String("invalid".into()), 0, 0),
    ] {
        root.insert("PortalCooldown", saved);
        let mut data = PlayerData::from_nbt(root, id)?;
        let mut cooldown = data.portal_cooldown();
        assert_eq!(cooldown, value);
        life::process_portal_cooldown(&mut cooldown);
        data.set_portal_cooldown(cooldown);
        root = data.into_nbt();
        assert_eq!(root.get("PortalCooldown"), Some(&Tag::Int(next)));
    }
    Ok(())
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn portal_cooldown_reopens_from_the_confirmed_player_profile() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let profile = Profile {
        name: "Portal".into(),
        id: [3; 16],
        properties: Vec::new(),
    };
    let settings = PlaySettings::default();
    let (mut player, mut data) = Player::load(&world, &profile, &settings, &registry)?;
    assert_eq!(player.life.portal_cooldown, 0);
    assert!(!player.life.end_credits.seen);
    player.life.end_credits.seen = true;
    player.confirmed = Some(player.pose);
    player.life.portal_cooldown = 301;
    life::process_portal_cooldown(&mut player.life.portal_cooldown);
    player.save(&world.players, &mut data, &registry)?;
    let (restored, _) = Player::load(&world, &profile, &settings, &registry)?;
    assert_eq!(restored.life.portal_cooldown, 300);
    assert!(restored.life.end_credits.seen);
    assert!(!restored.watching_credits());
    assert!(restored.life.pending_end.is_none());
    assert!(restored.life.portal.is_none());
    assert!(!restored.life.changing_dimension);
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn raid_omen_origin_is_only_consumed_by_an_eligible_final_tick() -> io::Result<()> {
    use crate::effects::{Details, Kind};
    let mut player = Player::default();
    let position = Some([18, 67, -30]);
    let effect = Details {
        duration: 2,
        amplifier: 0,
        ambient: false,
        visible: true,
        icon: true,
    };
    player.life.raid_omen_position = position;
    player.life.effects.give(Kind::RaidOmen, effect)?;
    assert!(!player.consume_raid_omen());
    player.life.effects.clear();
    assert!(!player.consume_raid_omen());
    assert_eq!(player.life.raid_omen_position, position);
    player.life.effects.give(Kind::RaidOmen, effect)?;
    assert!(player.life.effects.tick(3).is_empty());
    player.abilities.mode = GameMode::Spectator;
    assert!(!player.consume_raid_omen());
    assert_eq!(player.life.raid_omen_position, position);
    player.abilities.mode = GameMode::Survival;
    assert!(player.consume_raid_omen());
    assert!(!player.consume_raid_omen());
    assert_eq!(player.life.raid_omen_position, None);
    player.life.raid_omen_position = position;
    player.life.effects.give(
        Kind::RaidOmen,
        Details {
            duration: -1,
            ..effect
        },
    )?;
    player.life.age = 2;
    assert!(!player.consume_raid_omen());
    player.life.age = 1;
    assert!(player.consume_raid_omen());
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod import_tests;

#[test]
#[cfg(any(target_os = "linux", windows))]
fn dedicated_java_world_reopens_edits_and_playerdata_in_place() -> io::Result<()> {
    use crate::chunk::{BlockState, DATA_VERSION};
    use crate::level::{ANVIL_VERSION, LevelMetadata, SessionLock};
    use crate::nbt::{Compound, Tag};
    use crate::play::{DedicatedWorld, LocalServer};
    use crate::properties::ServerProperties;
    use crate::storage::{Compression, flat_chunk, write_new_chunks};

    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let world_path = root.join("existing");
    let region = world_path.join("region");
    std::fs::create_dir_all(&region)?;
    let data = [
        ("DataVersion", Tag::Int(DATA_VERSION)),
        (
            "Version",
            Tag::Compound([("Id", Tag::Int(DATA_VERSION))].into_iter().collect()),
        ),
        ("version", Tag::Int(ANVIL_VERSION)),
        ("SpawnX", Tag::Int(40)),
        ("SpawnY", Tag::Int(64)),
        ("SpawnZ", Tag::Int(40)),
        ("Time", Tag::Long(200)),
        ("CustomMetadata", Tag::String("preserve me".into())),
        ("RandomSeed", Tag::Long(1234)),
        ("Difficulty", Tag::Byte(3)),
        ("DifficultyLocked", Tag::Byte(1)),
        ("raining", Tag::Byte(1)),
        ("rainTime", Tag::Int(2000)),
        ("BorderSize", Tag::Double(400.0f64.to_bits())),
        (
            "GameRules",
            Tag::Compound(
                [("keepInventory", Tag::String("true".into()))]
                    .into_iter()
                    .collect(),
            ),
        ),
    ]
    .into_iter()
    .collect::<Compound>();
    let metadata = LevelMetadata::from_nbt([("Data", Tag::Compound(data))].into_iter().collect())?;
    // Exercise recovery from level.dat_old as well as both dimension layouts.
    let level = world_path.join("level.dat");
    let backup = world_path.join("level.dat_old");
    metadata.write_new(&backup)?;
    let original_level = std::fs::read(&backup)?;
    let saved_metadata = || -> io::Result<LevelMetadata> {
        let saved = LevelMetadata::read(&level)?;
        let mut expected = metadata.clone();
        expected.set_game_time(saved.game_time);
        assert_eq!(saved.as_nbt(), expected.as_nbt());
        Ok(saved)
    };
    let nether = root.join("existing_nether/DIM-1");
    let end = world_path.join("DIM1");
    std::fs::create_dir_all(&nether)?;
    std::fs::create_dir_all(&end)?;
    let key = ChunkPos::new(2, 2);
    let at = [40, 64, 40];
    let mut chunk = flat_chunk(key);
    let gold = BlockState::new("minecraft:gold_block");
    let diamond = BlockState::new("minecraft:diamond_block");
    chunk
        .set_block(at[0], at[1], at[2], gold.clone())
        .map_err(io::Error::other)?;
    write_new_chunks(&region, key.into(), &[chunk], Compression::Deflate, 0)?;

    let player_dir = world_path.join("players/data");
    std::fs::create_dir_all(&player_dir)?;
    let profile = Profile {
        name: "Traveler".into(),
        id: [5; 16],
        properties: Vec::new(),
    };
    let file = player_dir.join("05050505-0505-0505-0505-050505050505.dat");
    let mut saved = PlayerData::new_creative(
        &profile.name,
        profile.id,
        PlayerPose {
            pos: [41.5, 66., 42.5],
            rotation: [12., 0.],
            grounded: false,
        },
    )?;
    saved.set_stack(
        0,
        Some(crate::player_data::Item::new("minecraft:stone", 3)?),
    )?;
    let original_profile = crate::nbt::encode_gzip_save(saved.as_nbt())?;
    std::fs::write(&file, &original_profile)?;
    let registry = Arc::new(RegistrySnapshot::load(crate::assets_path::resolve(
        crate::registry::VANILLA_SNAPSHOT,
    ))?);
    let properties = ServerProperties::from_bytes(
        b"level-name=existing\nonline-mode=false\nserver-port=0\nserver-ip=127.0.0.1\n",
    )?;
    let settings = PlaySettings::default();
    let boot = || {
        LocalServer::with_properties(
            DedicatedWorld::resolve(root, &properties)?,
            registry.clone(),
            settings.clone(),
        )
    };
    for reopen in [false, true] {
        let server = boot()?;
        let world = &server.world;
        assert!(SessionLock::is_locked(&world_path)?);
        assert!(SessionLock::is_locked(root.join("existing_nether"))?);
        assert!(!world_path.join("DIM1/session.lock").exists());
        let err = boot().err().expect("live world lock");
        assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
        assert!(err.to_string().contains("session.lock"));
        assert_eq!(world.seed(), Some(1234));
        assert_eq!(world.spawn().pos, [40.5, 64., 40.5]);
        assert_eq!(
            world.difficulty(properties.difficulty),
            (crate::properties::Difficulty::Hard, true)
        );
        assert_eq!(world.border_at(200).size, 400.);
        assert!(world.initial_weather().clock.data.raining);
        assert!(server.game_rules().keep_inventory);
        assert_eq!(
            server
                .worlds
                .get(BuiltinDimension::Nether)
                .unwrap()
                .directory,
            nether
        );
        assert_eq!(
            server.worlds.get(BuiltinDimension::End).unwrap().directory,
            end
        );
        let (view, _) = world.watch(key)?;
        assert_eq!(
            view.block(at),
            Some(if reopen {
                diamond.clone()
            } else {
                gold.clone()
            })
        );
        let (mut player, mut data) = Player::load(world, &profile, &settings, &registry)?;
        assert_eq!(
            player.pose.pos,
            [if reopen { 43.5 } else { 41.5 }, 66., 42.5]
        );
        assert_eq!(
            player.inventory[0].as_ref().unwrap().count,
            if reopen { 5 } else { 3 }
        );
        if !reopen {
            assert!(world.set_block(&view, at, diamond.clone())?);
            player.pose.pos[0] = 43.5;
            player.confirm_pose(world);
            player.inventory[0] = Some(crate::player_data::Item::new("minecraft:stone", 5)?);
            player.save(&world.players, &mut data, &registry)?;
        }
        drop(view);
        let before_save = server.time.on_global(world, |time| Ok(time.game_time()))?;
        server.save_all(true)?;
        let checkpoint = saved_metadata()?;
        assert!((before_save..=server.time.game_time()).contains(&checkpoint.game_time));
        let checkpoint_bytes = std::fs::read(&level)?;
        let checkpoint_backup = std::fs::read(&backup)?;
        if !reopen {
            assert!(checkpoint.game_time > metadata.game_time);
            assert_eq!(checkpoint_backup, original_level);
        }
        let time = server.time.clone();
        server.shutdown()?;
        let final_time = saved_metadata()?.game_time;
        assert_eq!(final_time, time.game_time());
        if final_time == checkpoint.game_time {
            assert_eq!(std::fs::read(&level)?, checkpoint_bytes);
            assert_eq!(std::fs::read(&backup)?, checkpoint_backup);
        } else {
            assert_eq!(std::fs::read(&backup)?, checkpoint_bytes);
        }
        assert!(!SessionLock::is_locked(&world_path)?);
    }
    assert_eq!(
        std::fs::read(file.with_extension("dat_old"))?,
        original_profile
    );
    assert!(!world_path.join("rustolia.copy").exists());

    let mut newer = metadata.into_nbt();
    let Some(Tag::Compound(fields)) = newer.get_mut("Data") else {
        unreachable!("level metadata has a Data compound");
    };
    fields.insert("DataVersion", Tag::Int(DATA_VERSION + 1));
    std::fs::write(level, crate::nbt::encode_gzip_save(&newer)?)?;
    let error = boot().err().expect("newer primary metadata cannot boot");
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert!(error.to_string().contains("DataVersion"));
    assert!(!SessionLock::is_locked(&world_path)?);
    Ok(())
}

#[test]
fn permanent_invulnerability_survives_profile_save_and_load() -> io::Result<()> {
    use crate::nbt::Tag;

    let registry = crate::registry::terrain_registry(&[]);
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let profile = Profile {
        name: "Traveler".into(),
        id: [7; 16],
        properties: Vec::new(),
    };
    let settings = PlaySettings::default();
    let mut saved = PlayerData::new_creative(&profile.name, profile.id, world.spawn().into())?;
    saved.set_abilities(PlayerAbilities::new(GameMode::Survival))?;
    assert!(!saved.permanently_invulnerable());
    saved.set_permanently_invulnerable(true);
    world.players.save(&saved)?;

    let (mut player, mut saved) = Player::load(&world, &profile, &settings, &registry)?;
    assert_eq!(player.abilities.mode, GameMode::Survival);
    assert!(player.life.invulnerable);
    player.confirm_pose(&world);
    player.save(&world.players, &mut saved, &registry)?;
    assert_eq!(
        world.players.load(profile.id)?.unwrap().as_nbt().get("Invulnerable"),
        Some(&Tag::Byte(1))
    );
    player.life.invulnerable = false;
    player.save(&world.players, &mut saved, &registry)?;
    let (restored, saved) = Player::load(&world, &profile, &settings, &registry)?;
    assert!(!restored.life.invulnerable);
    assert_eq!(saved.as_nbt().get("Invulnerable"), Some(&Tag::Byte(0)));
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
fn autosave_excludes_transient_modifiers_without_changing_live_health() -> io::Result<()> {
    use crate::attributes::{Key, Native};
    let registry = crate::registry::terrain_registry(&[]);
    let dir = tempfile::tempdir()?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let profile = Profile {
        name: "Jamie".into(),
        id: [7; 16],
        properties: Vec::new(),
    };
    let mut player = Player::default();
    player.confirmed = Some(player.pose);
    let mut data = PlayerData::new_creative(&profile.name, profile.id, player.pose.into())?;
    let mut mount = crate::mobs::Mob::new(1, crate::mobs::Kind::Pig, Default::default(), true)?;
    mount.save_entity = false;
    data.set_native_mount(Some((mount.uuid, mount.save())))?;
    let key = Key::MaxHealth;
    let native = Native::new(20.);
    for edit in ["add probe:permanent 3 0", "transient probe:bonus 5 0"] {
        assert!(player.attributes.plugin_edit(key, &native, edit));
        player.life.transient_modifiers.record(key, edit);
    }
    player.life.state.health = 27.;
    for _ in 0..2 {
        player.save(&world.players, &mut data, &registry)?;
        assert_eq!(player.max_health(), 28.);
        assert_eq!(player.life.state.health, 27.);
        assert_eq!(
            player.attributes.amount(key, &native, "probe:bonus"),
            Some(5.)
        );
    }
    let (restored, saved) = Player::load(&world, &profile, &PlaySettings::default(), &registry)?;
    assert!(saved.as_nbt().get("RootVehicle").is_none());
    assert_eq!(saved.attributes()?.names(key, &native), ["probe:permanent"]);
    assert_eq!(restored.max_health(), 23.);
    assert_eq!(restored.life.state.health, 23.);
    assert_eq!(
        restored.attributes.amount(key, &native, "probe:bonus"),
        None
    );
    executor.shutdown().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires the registry snapshot"]
fn online_login_rebinds_offline_inventory_only_after_validation() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let registry = RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT)?;
    let (world, executor) = World::open(dir.path(), TickRate::default())?;
    let profile = Profile {
        name: "Traveler".into(),
        id: [7; 16],
        properties: vec![],
    };
    let offline = crate::protocol::Profile::offline(&profile.name)?.id;
    let mut saved = PlayerData::new_creative(&profile.name, offline, world.spawn().into())?;
    saved.set_stack(0, Some(Item::new("minecraft:stone", 17)?))?;
    saved.set_dimension(BuiltinDimension::End);
    world.players.save(&saved)?;
    let path = crate::player_data::player_path(dir.path(), offline);
    let original = std::fs::read(&path)?;
    let settings = PlaySettings {
        verifier: Some(Arc::new(
            crate::protocol::online::MinecraftSessionVerifier::new(false),
        )),
        ..Default::default()
    };
    assert!(Player::load(&world, &profile, &settings, &registry).is_err());
    assert_eq!(std::fs::read(&path)?, original);
    assert!(world.players.load(profile.id)?.is_none());
    saved.set_dimension(BuiltinDimension::Overworld);
    world.players.save(&saved)?;
    let original = std::fs::read(&path)?;
    let (player, data) = Player::load(&world, &profile, &settings, &registry)?;
    assert_eq!(player.inventory[0].as_ref().unwrap().count, 17);
    assert_eq!(data.uuid, profile.id);
    assert!(!path.exists());
    assert_eq!(
        std::fs::read(path.with_extension("dat.offline-read"))?,
        original
    );
    assert_eq!(
        world.players.load(profile.id)?.unwrap().as_nbt(),
        data.as_nbt()
    );
    let (rejoined, _) = Player::load(&world, &profile, &settings, &registry)?;
    assert_eq!(rejoined.inventory[0], player.inventory[0]);
    executor.shutdown().unwrap();
    Ok(())
}
