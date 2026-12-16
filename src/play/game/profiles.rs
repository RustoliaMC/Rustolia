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
            world.players.load(profile.id)?,
        )
    }

    pub(super) fn load_from(
        world: &World,
        profile: &Profile,
        settings: &PlaySettings,
        registry: &RegistrySnapshot,
        saved: Option<PlayerData>,
    ) -> io::Result<(Self, PlayerData)> {
        let default_mode = *world.default_mode.lock().unwrap();
        let mut data = match saved {
            Some(data) => data,
            None => {
                let spawn = world.player_spawn(registry)?;
                let mut data = PlayerData::new_creative(&profile.name, profile.id, spawn.into())?;
                data.set_dimension(world.dimension());
                data.set_abilities(PlayerAbilities::new(default_mode))?;
                data
            }
        };
        data.check_import_login(
            world.copied(),
            settings.verifier.is_some(),
            &profile.name,
            registry,
        )?;
        if data.uuid != profile.id
            || data.builtin_dimension()? != world.dimension()
            || !allowed(data.pose.pos)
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
            .flatten()
            .any(|item| !crate::menu::supported_with_registry(item, registry))
        {
            return Err(invalid("saved player requires component-aware inventory"));
        }
        data.set_name(&profile.name)?;
        let pose = Pose {
            pos: data.pose.pos,
            rotation: data.pose.rotation,
            grounded: data.pose.grounded,
        };
        let mut abilities = data.abilities()?;
        if settings.force_mode {
            abilities.change_mode(default_mode, pose.grounded);
        }
        // A disconnect on the death screen is not a respawn request.
        // Retain the death location and health through the next login.
        let mut state = data.vitals()?;
        let exposure = data.exposure()?;
        let mut effects = data.active_effects()?;
        let attributes = data.attributes()?;
        attributes.cap_absorption(&mut effects);
        state.health = state.health.min(attributes.max_health(20., &effects));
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
                raid_omen_position: data.raid_omen_position()?,
                portal_cooldown: data.portal_cooldown(),
                end_credits: life::end::Credits::new(data.seen_credits()),
                effects,
                state,
                exposure,
                previous_death: data.last_death()?,
                last_hurt_by_player: data.last_hurt_by_player()?,
                respawn: data.respawn_config()?,
                // ServerPlayer clears the sleeping pose on login without
                // moving the player or attempting to modify the saved bed.
                sleep_ticks: data.sleep_ticks()?,
                respawn_experience: data.respawn_experience()?,
                ..Default::default()
            },
            abilities,
            pose,
            confirmed_dimension: world.dimension(),
            selected: data.selected,
            inventory: std::array::from_fn(|i| data.inventory(i).unwrap().clone()),
            ender: containers::EnderChest::load(&data, &settings.purpur_containers)?,
            ..Self::default()
        };
        player.attack.smash_particles = data.smash_particles();
        player.attack.impulse.load(&data)?;
        if data.fall_flying() {
            // PlayerList's initial connection.teleport uses Vec3.ZERO
            // regardless of the incoming entity Motion.
            player.restore_glide([0.; 3]);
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
        self.write_profile(data, pose, self.confirmed_dimension)?;
        for (i, slot) in self.settled_inventory(registry)?.into_iter().enumerate() {
            data.set_stack(i, slot)?;
        }
        store.save(data)?;
        self.stats.save(store, data.uuid);
        if let Some(progress) = &self.advancements {
            progress.save(store, data.uuid);
        }
        Ok(())
    }

    fn write_profile(
        &self,
        data: &mut PlayerData,
        pose: Pose,
        dimension: crate::level::BuiltinDimension,
    ) -> io::Result<()> {
        data.set_pose(pose.into())?;
        data.set_dimension(dimension);
        if !data.is_imported() {
            data.set_sleep(self.life.sleep_ticks, self.sleeping_pos())?;
        }
        data.set_abilities(self.abilities)?;
        // Health must be validated against the current effects.
        data.set_active_effects(&self.life.effects)?;
        data.set_attributes(&self.attributes);
        data.set_vitals(self.life.state)?;
        data.set_last_hurt_by_player(self.life.last_hurt_by_player)?;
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
        self.write_profile(&mut data, self.pose, session.world.dimension())?;
        for (i, slot) in self.inventory.iter().cloned().enumerate() {
            data.set_stack(i, slot)?;
        }
        let mut fields = data.into_nbt();
        fields.remove("DataVersion");
        if let Some(item) = &self.inventory[self.selected] {
            fields.insert("SelectedItem", item.compound(None));
        }
        Ok(fields)
    }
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
    player.confirmed_dimension = BuiltinDimension::Nether;
    player.life.previous_death = Some(("minecraft:the_end".into(), [-3, 50, 20]));
    player.save(&world.players, &mut data, &registry)?;
    let saved = world.players.load(profile.id)?.unwrap();
    assert_eq!(saved.builtin_dimension()?, BuiltinDimension::Nether);
    assert_eq!(saved.pose.pos, origin.pos);
    assert_eq!(saved.last_death()?, player.life.previous_death);
    assert!(Player::load_from(&world, &profile, &settings, &registry, Some(saved)).is_err());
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
