use super::*;
use crate::level::{BuiltinDimension, MountedJava};
use crate::registry::VANILLA_SNAPSHOT;

pub(super) mod generator;

impl World {
    #[cfg(test)]
    pub(in crate::play) fn open_java(
        mount: Arc<MountedJava>,
        settings: &PlaySettings,
    ) -> io::Result<(Self, Executor)> {
        Self::start_java(mount, settings, None)
    }

    pub(in crate::play) fn start_java(
        mount: Arc<MountedJava>,
        settings: &PlaySettings,
        registry: Option<&Arc<RegistrySnapshot>>,
    ) -> io::Result<(Self, Executor)> {
        let root = mount.path.clone();
        let (save, registry) = Save::open_java(mount, registry, None)?;
        let (mut world, executor) = Self::start(&root, settings, save)?;
        world.registry = registry;
        Ok((world, executor))
    }

    pub(in crate::play) fn open_java_dimension(
        &self,
        settings: &PlaySettings,
        id: BuiltinDimension,
    ) -> io::Result<Option<(Self, Executor, PathBuf)>> {
        let Some(mount) = self.save.java.as_ref().expect("Java world").dimension(id)? else {
            return Ok(None);
        };
        let path = mount.path.clone();
        let (world, executor) = Self::start_java(mount, settings, self.registry.as_ref())?;
        Ok(Some((world, executor, path)))
    }

    pub(in crate::play) fn open_java_custom_dimension(
        &self,
        settings: &PlaySettings,
        key: &str,
        generator: Generator,
        registry: &Arc<RegistrySnapshot>,
    ) -> io::Result<(Self, Executor, PathBuf)> {
        let mount = self.save.java.as_ref().expect("Java world")
            .custom_dimension(key, generator.dimension())?;
        let path = mount.path.clone();
        let (save, _) = Save::open_java(mount, Some(registry), Some(generator))?;
        let (mut world, executor) = Self::start(&path, settings, save)?;
        world.registry = Some(registry.clone());
        Ok((world, executor, path))
    }

    pub(in crate::play) fn in_place_java(&self) -> bool {
        self.save.java.is_some()
    }

    // A mob can enter a generated column that has never needed a block save.
    // Publish its terrain first so the next mount can adopt its entity record.
    pub(in crate::play::world) fn ensure_java_mob_terrain(&self, pos: ChunkPos) -> io::Result<()> {
        let _file = self.files[stripe(pos)].lock().unwrap();
        let columns = self.save.load_columns(std::iter::once(pos), None)?;
        let Some(column) = columns.first().filter(|c| c.editable) else {
            return Err(invalid("Java mob occupies a read-only terrain column"));
        };
        if column.generated {
            let pending = self.dirty.pending(pos);
            let chunk = pending.as_ref().map(|chunk| chunk.read().unwrap().clone());
            self.save.write(chunk.as_deref().unwrap_or(&column.data))?;
        }
        Ok(())
    }

    pub(in crate::play) fn flush_java_directories(&self) -> io::Result<()> {
        self.save.check_writer()?;
        File::open(&self.save.directory)?.sync_all()?;
        if self.builtin_dimension() == Some(BuiltinDimension::Overworld) {
            self.players.flush_directory()?;
            let data = self.save.root().join("data");
            if data.try_exists()? {
                level::check_directory(&data)?;
                File::open(data)?.sync_all()?;
            }
        }
        File::open(self.save.root())?.sync_all()
    }

    pub(in crate::play) fn hardcore(&self) -> bool {
        self.difficulty.as_ref().map_or_else(
            || self.java_hardcore().unwrap_or(false),
            |settings| settings.hardcore(),
        )
    }

    pub(in crate::play) fn java_hardcore(&self) -> Option<bool> {
        self.save.java_hardcore
    }
}

impl Save {
    fn open_java(
        mount: Arc<MountedJava>,
        registry: Option<&Arc<RegistrySnapshot>>,
        custom: Option<Generator>,
    ) -> io::Result<(Self, Option<Arc<RegistrySnapshot>>)> {
        let id = mount.id;
        let metadata = mount.metadata()?;
        metadata.require_current()?;
        let dimension = mount.layout(id)?;
        let overrides = dimension.level_overrides()?;
        let options = if custom.is_none() {
            mount.generation_options(&dimension, &metadata)?
        } else {
            None
        };
        let mut terrain = None;
        if let Some(options) = &options {
            match generator::build(
                mount.primary_path(),
                id,
                registry,
                options.seed,
                options.structures,
                options.stem.as_ref(),
            ) {
                Ok(pair) => terrain = Some(pair),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::Unsupported
                    ) =>
                {
                    eprintln!("Missing Java chunks in {} are read-only: {error}", id.id());
                }
                Err(error) => return Err(error),
            }
        }
        let (generator, registry) = terrain.unzip();
        let seed = custom.as_ref().map(Generator::seed).or_else(|| options.map(|options| options.seed));
        let (name, locked) = overrides.as_ref().map_or(
            (metadata.difficulty.as_str(), metadata.difficulty_locked),
            |local| (local.difficulty.as_str(), local.difficulty_locked),
        );
        let difficulty = match name {
            "peaceful" => crate::properties::Difficulty::Peaceful,
            "easy" => crate::properties::Difficulty::Easy,
            "normal" => crate::properties::Difficulty::Normal,
            "hard" => crate::properties::Difficulty::Hard,
            _ => return Err(invalid("invalid Java world difficulty")),
        };
        let game_time = overrides
            .as_ref()
            .map_or(metadata.game_time, |local| local.game_time);
        let border = dimension
            .world_border_at(game_time)?
            .map_or_else(|| metadata.world_border(game_time), Ok)?;
        let weather = SavedWeather::from_dimension_or(&dimension, || metadata.weather())?;
        let spawn = overrides
            .as_ref()
            .map_or(&metadata.spawn, |local| &local.spawn);
        let spawn = if let Some(generator) = &custom {
            if spawn.dimension == dimension.id {
                spawn.clone()
            } else {
                level::Spawn {
                    dimension: dimension.id.clone(),
                    pos: spawn::dimension_spawn(generator)?,
                    yaw: 0.,
                    pitch: 0.,
                }
            }
        } else {
            MountedJava::dimension_spawn(id, spawn)
        };
        let [x, y, z] = spawn.pos;
        let rotation = [spawn.yaw, spawn.pitch];
        let spawn = Pose {
            pos: [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
            rotation,
            grounded: false,
        };
        if !super::super::game::allowed(spawn.pos) {
            return Err(invalid("Java world spawn outside supported bounds"));
        }
        let directory = dimension.region_dir();
        fs::create_dir_all(&directory)?;
        level::check_directory(&directory)?;
        let save = Self {
            journal: storage::PairJournal::open(&directory)?,
            directory,
            marker: mount.path.join("session.lock"),
            lock: None,
            session: None,
            java: Some(mount),
            java_hardcore: Some(
                overrides
                    .as_ref()
                    .map_or(metadata.hardcore, |local| local.hardcore),
            ),
            copies: Default::default(),
            terrain_write: Mutex::new(()),
            invalidated_light: Mutex::new(HashMap::new()),
            difficulty: Some((difficulty, locked)),
            view_distance: overrides.as_ref().and_then(|local| local.view_distance),
            simulation_distance: overrides
                .as_ref()
                .and_then(|local| local.simulation_distance),
            border,
            weather,
            generator: custom.map(Arc::new).or(generator),
            poi: Default::default(),
            pristine: Default::default(),
            foreground: Default::default(),
            background: Default::default(),
            seed,
            spawn,
        };
        Ok((save, registry))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::nbt::{Compound, Tag};
    use crate::storage::replace_inline;
    use std::time::{Duration, Instant};

    fn write_record(region: &Path, pos: ChunkPos, fields: &Compound) -> io::Result<()> {
        replace_inline(
            region,
            RegionChunk {
                chunk: pos,
                timestamp: 125,
                compression: Compression::Gzip,
                bytes: &nbt::write_file(fields).map_err(io::Error::other)?,
            },
        )
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn mounted_java_adopts_living_mobs_and_preserves_unknown_entities() -> io::Result<()> {
        use crate::auxiliary::{EntityChunk, EntityPose, EntityRecord};
        use crate::mobs::{Kind, Mob};
        use crate::player_data::Item;
        use crate::trading::Offer;

        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let region = root.join("region");
        fs::rename(crate::play::world::tests::java_world(root), &region)?;
        let level_path = root.join("level.dat");
        let level_bytes = fs::read(&level_path)?;
        let lock_path = root.join("session.lock");
        fs::write(&lock_path, "mounted world")?;
        let lock_bytes = fs::read(&lock_path)?;

        let pos = ChunkPos::new(0, 0);
        let mut chunk = storage::flat_chunk(pos);
        chunk
            .set_block(1, 64, 0, BlockState::new("minecraft:ender_chest"))
            .map_err(io::Error::other)?;
        assert!(chunk.set_ender_chest(1, 64, 0)?);
        let mut terrain = chunk.into_nbt();
        terrain.insert("foreign_chunk", Tag::Long(9876));
        let Some(Tag::List(block_entities)) = terrain.get_mut("block_entities") else {
            panic!("missing ender chest");
        };
        let [Tag::Compound(chest)] = block_entities.as_mut_slice() else {
            panic!("expected exactly one block entity");
        };
        chest.insert("foreign_block_entity", Tag::Int(26));
        write_record(&region, pos, &terrain)?;
        let terrain_bytes = fs::read(region.join("r.0.0.mca"))?;

        let pose = |x| EntityPose {
            pos: [x, 64., 8.5],
            ..Default::default()
        };
        let mut villager = Mob::new(1, Kind::Villager, pose(4.5), true)?;
        villager.villager.profession = "minecraft:farmer";
        villager.villager.level = 2;
        villager.custom_name = Some("The farmer".into());
        villager.villager.trades.offers = Some(Arc::from([Offer {
            buy: Item::new("minecraft:wheat", 20)?,
            buy_b: None,
            sell: Item::new("minecraft:emerald", 1)?,
            uses: 2,
            max_uses: 16,
            xp: 2,
            multiplier: 0.05,
            demand: 1,
            special: 0,
            reward_exp: true,
            ignore_discounts: false,
        }]));
        let mut villager_tag = villager.save();
        // Give the original record a different byte order from Mob::save.
        let id = villager_tag.remove("id").unwrap();
        villager_tag.insert("id", id);

        let mut golem = Mob::new(2, Kind::IronGolem, pose(8.5), true)?;
        golem.golem.player_created = true;
        let zombie = Mob::new(3, Kind::Zombie, pose(12.5), true)?;
        let mut zombie_tag = zombie.save();
        zombie_tag.insert("SomeModData", Tag::String("keep-me".into()));
        let custom_compound = Tag::Compound([("Score", Tag::Int(42))].into_iter().collect());
        zombie_tag.insert("CustomCompound", custom_compound.clone());
        let unknown_uuid = [0x71; 16];
        let mut unknown = EntityRecord::create("somemod:unknown_entity", unknown_uuid, pose(2.5))?;
        unknown.insert("CustomCompound", custom_compound.clone());
        let mut entities = EntityChunk::new(pos);
        entities.insert(villager_tag.clone())?;
        entities.insert(zombie_tag.clone())?;
        entities.insert(unknown.clone())?;
        entities.insert(golem.save())?;
        let directory = root.join("entities");
        fs::create_dir(&directory)?;
        write_record(&directory, pos, entities.as_nbt())?;

        let settings = PlaySettings::default();
        let registry = Arc::new(RegistrySnapshot::load(crate::assets_path::resolve(
            VANILLA_SNAPSHOT,
        ))?);
        let roster = crate::play::Roster::default();
        let read_entities = || {
            let raw = RegionFile::open(&directory, pos.into())?
                .read(pos)?
                .unwrap();
            let fields =
                nbt::read_file(&raw, nbt::Limits::uncompressed()).map_err(io::Error::other)?;
            EntityChunk::from_nbt(pos, fields)
        };

        let check = |world: &World, health| {
            let groups = world.mob_snapshot(pos);
            let active = groups
                .iter()
                .flat_map(|group| group.iter())
                .collect::<Vec<_>>();
            assert_eq!(active.len(), 3);
            let farmer = active.iter().find(|mob| mob.uuid == villager.uuid).unwrap();
            assert_eq!(farmer.villager.profession, "minecraft:farmer");
            assert_eq!(farmer.villager.level, 2);
            assert_eq!(farmer.custom_name.as_deref(), Some("The farmer"));
            assert_eq!(farmer.save().get("Offers"), villager_tag.get("Offers"));
            let iron = active.iter().find(|mob| mob.uuid == golem.uuid).unwrap();
            assert!(iron.golem.player_created);
            assert_eq!(iron.health, 100.);
            let live = active.iter().find(|mob| mob.uuid == zombie.uuid).unwrap();
            assert_eq!(live.health, health);
            let saved = live.save();
            for key in ["SomeModData", "CustomCompound"] {
                assert_eq!(saved.get(key), zombie_tag.get(key));
            }
            let ground = world.ground.get().unwrap();
            assert!(ground.has_identity(unknown_uuid));
            assert!(!ground.has_identity(zombie.uuid));
            live.id
        };
        let mut checkpoint_bytes = None;
        let mut health = 20.;
        for round in 0..2 {
            let (mut world, executor) = World::open_java(MountedJava::primary(root)?, &settings)?;
            assert!(world.in_place_java());
            world.registry = Some(registry.clone());
            world.time = Some(crate::play::time::Time::start(
                root, &registry, &world, None,
            )?);
            world.install_ground(
                root,
                registry.clone(),
                settings.drop_settings,
                settings.orb_settings,
            )?;
            let view = if round == 0 {
                let (view, _) = world.watch(pos)?;
                let control = world.live.control(pos).unwrap();
                control.post(crate::tick::Action::Pause).unwrap();
                world.call(pos, |_| ())?;
                world.call(pos, |_| ())?;
                assert!(control.is_frozen());
                Some(view)
            } else {
                None
            };
            world.install_mobs(root, registry.clone(), roster.entities(), &settings, false)?;

            let zombie_id = check(&world, health);
            if let Some(view) = view {
                let (hit, _) = world
                    .hit_mob(
                        &view,
                        crate::play::world::Hit {
                            entity: zombie_id,
                            player: 1,
                            uuid: villager.uuid,
                            eye: zombie.pose.pos,
                            reach: 3.,
                            damage: 7.,
                            knockback: [0.; 2],
                            sweep: None,
                            critical: false,
                            cooled: 1.,
                            disable_shield: false,
                        },
                    )?
                    .unwrap();
                assert!(hit.hurt);
                assert!(hit.lost > 0.);
                health -= hit.lost;
                check(&world, health);
            }
            world.save_ground_and_chunks(crate::play::PearlSave::All)?;
            let bytes = fs::read(directory.join("r.0.0.mca"))?;
            if let Some(previous) = checkpoint_bytes.replace(bytes) {
                assert_eq!(fs::read(directory.join("r.0.0.mca"))?, previous);
            }
            let disk = read_entities()?;
            assert_eq!(disk.entity_count(), 4);
            assert_eq!(
                disk.entities()
                    .iter()
                    .map(|e| e.uuid)
                    .collect::<std::collections::HashSet<_>>()
                    .len(),
                4
            );
            let Some(Tag::List(records)) = disk.as_nbt().get("Entities") else {
                panic!("missing entity records");
            };
            let by_uuid = |uuid| {
                let index = disk.entities().iter().position(|e| e.uuid == uuid).unwrap();
                let Tag::Compound(fields) = &records[index] else {
                    panic!("expected a standalone entity");
                };
                fields
            };
            let [farmer, opaque, iron, saved_zombie] =
                [villager.uuid, unknown_uuid, golem.uuid, zombie.uuid].map(by_uuid);
            for (saved, original) in [(farmer, &villager_tag), (opaque, &unknown)] {
                assert_eq!(
                    nbt::write_file(saved).map_err(io::Error::other)?,
                    nbt::write_file(original).map_err(io::Error::other)?
                );
            }
            assert_eq!(
                saved_zombie.get("SomeModData"),
                Some(&Tag::String("keep-me".into()))
            );
            assert_eq!(saved_zombie.get("CustomCompound"), Some(&custom_compound));
            assert_eq!(
                saved_zombie.get("Health"),
                Some(&Tag::Float(health.to_bits()))
            );
            assert_eq!(iron.get("PlayerCreated"), Some(&Tag::Byte(1)));
            assert!(!root.join("rustolia.mobs.dat").exists());
            assert_eq!(fs::read(&level_path)?, level_bytes);
            assert_eq!(fs::read(&lock_path)?, lock_bytes);
            assert_eq!(fs::read(region.join("r.0.0.mca"))?, terrain_bytes);
            if round == 1 {
                let (_view, _) = world.watch(pos)?;
                let deadline = Instant::now() + Duration::from_secs(5);
                while !world
                    .mob_snapshot(pos)
                    .iter()
                    .flat_map(|group| group.iter())
                    .any(|mob| mob.uuid == zombie.uuid && mob.ticks > zombie.ticks)
                {
                    assert!(Instant::now() < deadline, "mounted mobs did not tick");
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            executor.shutdown().unwrap();
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn mounted_java_adopts_non_mobs_and_passengers_losslessly() -> io::Result<()> {
        use crate::auxiliary::{EntityChunk, EntityLimits, EntityPose, EntityRecord};
        use crate::mobs::{Kind, Mob};
        use crate::player_data::Item;
        use std::collections::HashSet;

        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let region = root.join("region");
        fs::rename(crate::play::world::tests::java_world(root), &region)?;
        fs::write(root.join("session.lock"), "mounted world")?;
        let level_bytes = fs::read(root.join("level.dat"))?;
        let lock_bytes = fs::read(root.join("session.lock"))?;
        let pos = ChunkPos::new(0, 0);
        let mut terrain = storage::flat_chunk(pos).into_nbt();
        terrain.insert("foreign_chunk", Tag::Long(9876));
        write_record(&region, pos, &terrain)?;
        let terrain_bytes = fs::read(region.join("r.0.0.mca"))?;

        let uuid = |n| [n, 0, 0, 0, 0, 0, 0x40, 0, 0x80, 0, 0, 0, 0, 0, 0, 0];
        let pose = |x, y| EntityPose {
            pos: [x, y, 8.5],
            ..Default::default()
        };
        let create = |name, n, x| EntityRecord::create(name, uuid(n), pose(x, 64.));
        let living = |kind, n, x, y| -> io::Result<Compound> {
            let mut mob = Mob::new(1, kind, pose(x, y), false)?;
            mob.uuid = uuid(n);
            let mut fields = mob.save();
            fields.insert("CustomRider", Tag::Long(i64::from(n)));
            Ok(fields)
        };
        let tree = |mut mount: Compound, passengers: Vec<Compound>| {
            mount.insert(
                "Passengers",
                Tag::List(passengers.into_iter().map(Tag::Compound).collect()),
            );
            mount
        };

        let mut stand = create("minecraft:armor_stand", 1, 2.5)?;
        stand.insert("ShowArms", Tag::Byte(1));
        stand.insert("Health", Tag::Float(13_f32.to_bits()));
        stand.insert("CustomStandTag", Tag::String("stand-ok".into()));
        stand.insert(
            "Pose",
            Tag::Compound([("CustomJoint", Tag::Int(26))].into_iter().collect()),
        );
        let mut frame = create("minecraft:item_frame", 2, 4.5)?;
        frame.insert("block_pos", Tag::IntArray(vec![4, 64, 8]));
        frame.insert("Facing", Tag::Byte(2));
        frame.insert("ItemRotation", Tag::Byte(3));
        frame.insert("Item", Item::new("minecraft:diamond", 1)?.compound(None));
        frame.insert("CustomFrameTag", Tag::Int(7));
        let mut painting = create("minecraft:painting", 3, 6.5)?;
        painting.insert("block_pos", Tag::IntArray(vec![6, 64, 8]));
        painting.insert("facing", Tag::Byte(2));
        painting.insert("variant", Tag::String("minecraft:kebab".into()));
        painting.insert("CustomArt", Tag::String("art-ok".into()));
        let mut boat = create("minecraft:oak_boat", 4, 8.5)?;
        boat.insert("CustomVehicle", Tag::String("boat-ok".into()));
        let villager = living(Kind::Villager, 5, 8.5, 64.1875)?;
        let rabbit = living(Kind::Rabbit, 6, 8.5, 64.1875)?;
        let boat = tree(boat, vec![villager.clone(), rabbit.clone()]);
        let spider = living(Kind::Spider, 7, 10.5, 64.)?;
        let skeleton = living(Kind::Skeleton, 8, 10.5, 64.065)?;
        let chicken = living(Kind::Chicken, 9, 10.5, 64.8)?;
        let spider = tree(spider, vec![tree(skeleton.clone(), vec![chicken.clone()])]);
        let unknown = tree(
            create("somemod:unknown_vehicle", 10, 12.5)?,
            vec![living(Kind::Pig, 11, 12.5, 64.5)?],
        );
        let unsupported_rider = tree(
            create("minecraft:minecart", 12, 14.5)?,
            vec![create("somemod:custom_rider", 13, 14.5)?],
        );
        let mut cart = create("minecraft:minecart", 14, 11.5)?;
        cart.insert("CustomVehicle", Tag::String("cart-ok".into()));
        cart.insert("HasTicked", Tag::Byte(0));
        let pig = living(Kind::Pig, 15, 11.5, 64.1875)?;
        let cart = tree(cart, vec![pig.clone()]);
        let mut glowing_frame = frame.clone();
        let glow = create("minecraft:glow_item_frame", 16, 5.5)?;
        for (key, value) in glow.iter() {
            glowing_frame.insert(key.clone(), value.clone());
        }
        glowing_frame.insert("block_pos", Tag::IntArray(vec![5, 64, 8]));
        let records = [
            stand,
            frame,
            painting,
            boat,
            spider,
            unknown,
            unsupported_rider,
            cart,
            glowing_frame,
        ];
        let mut disk = EntityChunk::new(pos);
        for fields in &records {
            disk.insert(fields.clone())?;
        }
        let directory = root.join("entities");
        fs::create_dir(&directory)?;
        write_record(&directory, pos, disk.as_nbt())?;

        let settings = PlaySettings::default();
        let registry = Arc::new(RegistrySnapshot::load(crate::assets_path::resolve(
            VANILLA_SNAPSHOT,
        ))?);
        let roster = crate::play::Roster::default();
        let mut previous = None;
        for _ in 0..2 {
            let (mut world, executor) = World::open_java(MountedJava::primary(root)?, &settings)?;
            world.registry = Some(registry.clone());
            world.time = Some(crate::play::time::Time::start(
                root, &registry, &world, None,
            )?);
            world.install_ground(
                root,
                registry.clone(),
                settings.drop_settings,
                settings.orb_settings,
            )?;
            world.install_mobs(root, registry.clone(), roster.entities(), &settings, false)?;
            let world = Arc::new(world);
            world.bind_projectile_gateways();

            let stands = world.armor_stands(pos.into());
            assert_eq!(stands.len(), 1);
            assert_eq!(stands[0].uuid, uuid(1));
            assert_eq!(stands[0].health, 13.);
            assert_ne!(
                stands[0].appearance.flags & crate::player_data::StandAppearance::ARMS,
                0
            );
            let frames = world.item_frames(pos);
            assert_eq!(frames.len(), 2);
            assert_eq!(frames[0].uuid, uuid(2));
            assert_eq!(frames[0].item.as_ref().unwrap().id, "minecraft:diamond");
            assert_eq!(frames[0].rotation, 3);
            assert!(frames[1].glow);
            let paintings = world.paintings(pos.into());
            assert_eq!(paintings.len(), 1);
            assert_eq!(paintings[0].variant, "minecraft:kebab");
            assert_eq!(paintings[0].face, 2);
            let groups = world.mob_snapshot(pos);
            let mobs = groups.iter().flat_map(|g| g.iter()).collect::<Vec<_>>();
            assert_eq!(mobs.len(), 6);
            let mob = |n| mobs.iter().copied().find(|m| m.uuid == uuid(n)).unwrap();
            let vehicles = world.boat_snapshot(pos);
            assert_eq!(vehicles.len(), 2);
            let boat = vehicles.iter().find(|boat| boat.uuid == uuid(4)).unwrap();
            assert_eq!(boat.passengers(), vec![mob(5).id, mob(6).id]);
            assert_eq!(mob(5).brain.cart, Some(boat.id));
            assert_eq!(mob(6).brain.cart, Some(boat.id));
            let cart = vehicles.iter().find(|boat| boat.uuid == uuid(14)).unwrap();
            assert_eq!(cart.passengers(), vec![mob(15).id]);
            assert_eq!(mob(7).mob_passenger(), Some(mob(8).id));
            assert_eq!(mob(8).brain.mob_mount, Some(mob(7).id));
            assert_eq!(mob(8).mob_passenger(), Some(mob(9).id));
            assert_eq!(mob(9).brain.mob_mount, Some(mob(8).id));
            assert_eq!(
                boat.saved_vehicle()?.get("CustomVehicle"),
                records[3].get("CustomVehicle")
            );
            let ground = world.ground.get().unwrap();
            for n in [5, 6, 8, 9, 10, 11, 12, 13, 15] {
                assert!(ground.has_identity(uuid(n)));
            }

            world.save_ground_and_chunks(crate::play::PearlSave::All)?;
            let bytes = fs::read(directory.join("r.0.0.mca"))?;
            if let Some(previous) = previous.replace(bytes.clone()) {
                assert_eq!(bytes, previous);
            }
            let raw = RegionFile::open(&directory, pos.into())?
                .read(pos)?
                .unwrap();
            let data =
                nbt::read_file(&raw, nbt::Limits::uncompressed()).map_err(io::Error::other)?;
            let disk = EntityChunk::from_nbt(pos, data)?;
            assert_eq!(disk.entities().len(), records.len());
            let expected_roots = [1, 2, 3, 4, 7, 10, 12, 14, 16].map(uuid);
            assert_eq!(
                disk.entities()
                    .iter()
                    .map(|e| e.uuid)
                    .collect::<HashSet<_>>(),
                expected_roots.into_iter().collect::<HashSet<_>>()
            );
            let ids = disk.load_order(&EntityLimits::default());
            assert_eq!(ids.len(), 16);
            assert_eq!(
                ids.into_iter().map(|e| e.uuid).collect::<HashSet<_>>(),
                (1..=16).map(uuid).collect()
            );
            for (id, expected) in expected_roots.into_iter().zip(&records) {
                let actual = disk.record_nbt(id).unwrap();
                assert_eq!(
                    nbt::write_file(actual).map_err(io::Error::other)?,
                    nbt::write_file(expected).map_err(io::Error::other)?
                );
            }
            assert!(!root.join("rustolia.mobs.dat").exists());
            assert_eq!(fs::read(root.join("level.dat"))?, level_bytes);
            assert_eq!(fs::read(root.join("session.lock"))?, lock_bytes);
            assert_eq!(fs::read(region.join("r.0.0.mca"))?, terrain_bytes);
            executor.shutdown().unwrap();
        }
        Ok(())
    }

    #[test]
    fn mounted_java_and_staged_copy_advertise_different_commands() -> io::Result<()> {
        use crate::commands::CommandKind::*;
        use crate::play::game::command::available;

        let temp = tempfile::tempdir()?;
        let source = temp.path().join("source");
        fs::create_dir(&source)?;
        let region = crate::play::world::tests::java_world(&source);
        let staged = temp.path().join("staged");
        crate::level::copy_world(&source, &staged)?;
        let (copy, copy_executor) = World::open(&staged, PlaySettings::default().rate)?;
        fs::rename(region, source.join("region"))?;
        let settings = PlaySettings {
            datapack_management: false,
            ..PlaySettings::default()
        };
        let (java, java_executor) = World::open_java(MountedJava::primary(&source)?, &settings)?;
        assert!(copy.copied() && copy.staged_copy());
        assert!(java.copied() && java.in_place_java());
        let staged_commands = available(&copy, Some(4), true);
        let java_commands = available(&java, Some(4), true);
        assert!(!java_commands.contains(Reload));
        for kind in [Summon, ForceLoad, Fill, FillBiome, Place, Clone] {
            assert!(java_commands.contains(kind));
            assert!(!staged_commands.contains(kind));
        }
        for kind in [
            SaveAll,
            Advancement,
            DataPack,
            Data,
            Attribute,
            Ride,
            Locate,
            Item,
            Loot,
            Spectate,
            Waypoint,
            CanvasHelp,
            CanvasReload,
        ] {
            assert!(java_commands.contains(kind));
        }
        copy_executor.shutdown().unwrap();
        java_executor.shutdown().unwrap();
        drop(java);

        let settings = PlaySettings {
            datapack_management: true,
            ..settings
        };
        let (java, java_executor) = World::open_java(MountedJava::primary(&source)?, &settings)?;
        assert!(available(&java, Some(4), true).contains(Reload));
        java_executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn mounted_java_executes_live_commands() -> io::Result<()> {
        use crate::attributes::Key;
        use crate::commands::{Command, data::Selector};
        use crate::play::game::command::available;

        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let region = root.join("region");
        fs::rename(crate::play::world::tests::java_world(root), &region)?;
        let settings = PlaySettings::default();
        let registry = Arc::new(RegistrySnapshot::load(crate::assets_path::resolve(
            VANILLA_SNAPSHOT,
        ))?);
        let key = ChunkPos::new(-1, 0);
        let chest = [-9, 64, 8];
        let mut chunk = storage::flat_chunk(key);
        chunk
            .set_block(
                chest[0],
                chest[1],
                chest[2],
                BlockState::new("minecraft:chest"),
            )
            .map_err(io::Error::other)?;
        chunk.set_chest(chest[0], chest[1], chest[2], &vec![None; 27], &registry)?;
        write_record(&region, key, &chunk.into_nbt())?;
        let (mut world, executor) = World::open_java(MountedJava::primary(root)?, &settings)?;
        world.registry = Some(registry.clone());
        world.time = Some(crate::play::time::Time::start(
            root, &registry, &world, None,
        )?);
        world.install_ground(
            root,
            registry.clone(),
            settings.drop_settings,
            settings.orb_settings,
        )?;
        let roster = crate::play::Roster::default();
        world.install_mobs(root, registry.clone(), roster.entities(), &settings, false)?;
        let world = Arc::new(world);
        let (view, _) = world.watch(key)?;
        let control = world.live.control(key).unwrap();
        control.post(crate::tick::Action::Pause).unwrap();
        world.call(key, |_| ())?;
        world.call(key, |_| ())?;
        assert!(control.is_frozen());

        let origin = [-6.5, 64., 8.5];
        let commands = available(&world, Some(4), true);
        let parse = |text: &str| commands.parse(text, origin, &registry).unwrap();
        let summon = |text| {
            let Command::Summon { entity, pos } = parse(text) else {
                panic!("expected summon");
            };
            world.summon_command(&view, &entity, pos)
        };
        let pig = summon("/summon minecraft:pig")?;
        for command in [
            r#"/summon minecraft:zombie ~ ~ ~ {Health:12.0f}"#,
            "/summon minecraft:tnt ~ ~ ~ {fuse:40s}",
            "/summon minecraft:lightning_bolt",
            "/summon minecraft:armor_stand",
            "/summon minecraft:oak_boat ~ ~ ~ {Passengers:[{id:pig}]}",
            "/summon minecraft:minecart",
            "/summon minecraft:item_frame",
            "/summon minecraft:painting ~-2 ~ ~",
            "/summon minecraft:block_display ~ ~ ~ {block_state:{Name:stone}}",
            r#"/summon minecraft:falling_block ~ ~ ~ {BlockState:{Name:"minecraft:sand"}}"#,
            "/summon minecraft:fireball ~ ~ ~ {ExplosionPower:2b}",
            "/summon minecraft:arrow",
        ] {
            summon(command).map_err(|error| io::Error::other(format!("{command}: {error}")))?;
        }
        let mut selector = "@e[type=minecraft:pig]";
        let selector = Selector::read_entities(&mut selector, true)?;
        let mut targets = Vec::new();
        world.data_candidates(&selector, origin, &mut targets);
        let pig = targets.into_iter().find(|target| target.id == pig).unwrap();
        world.access_attributes(pig, true, |mob| {
            mob.attributes.set(Key::MaxHealth, 24.);
            Ok(())
        })?;
        assert_eq!(
            world.access_attributes(pig, false, |mob| Ok(mob.max_health()))?,
            24.
        );
        world.access_data(pig, |fields| {
            fields.insert("Health", Tag::Float(9_f32.to_bits()));
            Ok(())
        })?;
        assert_eq!(
            world.access_attributes(pig, false, |mob| Ok(mob.health))?,
            9.
        );
        world.block_data(chest, |fields| {
            fields.insert("CustomName", Tag::String("Mounted chest".into()));
            Ok(())
        })?;
        assert_eq!(
            world.block_data(chest, |fields| Ok(fields.get("CustomName").cloned()))?,
            Some(Tag::String("Mounted chest".into()))
        );

        let Command::Fill(fill) = parse("/fill -7 64 8 -7 64 8 minecraft:gold_block") else {
            panic!("expected fill");
        };
        assert_eq!(world.fill(fill).ok(), Some(1));
        let Command::Clone(clone) = parse("/clone -7 64 8 -7 64 8 -6 64 8") else {
            panic!("expected clone");
        };
        assert_eq!(world.clone_blocks(&world, &world, *clone).ok(), Some(1));
        let Command::FillBiome(biomes) = parse("/fillbiome -7 64 8 -7 64 8 minecraft:desert")
        else {
            panic!("expected fillbiome");
        };
        assert_eq!(world.fill_biomes(biomes).ok(), Some(1));
        assert_eq!(
            view.block([-6, 64, 8]),
            Some(BlockState::new("minecraft:gold_block"))
        );

        let Command::ForceLoad(crate::commands::ForceLoad::Change { from, to, add }) =
            parse("/forceload add -7 8")
        else {
            panic!("expected forceload");
        };
        let cell = |[x, z]: [i32; 2]| ChunkPos::new(x >> 4, z >> 4);
        assert_eq!(
            world.force_chunks(Force::Change {
                min: cell(from.resolve(origin)),
                max: cell(to.resolve(origin)),
                add,
            })?,
            [key]
        );
        assert_eq!(world.force_chunks(Force::Query(key))?, [key]);
        world.stop_forced_chunks()?;
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "requires the Canvas registry snapshot"]
    fn in_place_java_summon_custom_nbt_persists_live_mob() -> io::Result<()> {
        use crate::auxiliary::EntityChunk;
        use crate::commands::{Command, CommandSet};

        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::rename(
            crate::play::world::tests::java_world(root),
            root.join("region"),
        )?;
        let settings = PlaySettings::default();
        let registry = Arc::new(RegistrySnapshot::load(crate::assets_path::resolve(
            VANILLA_SNAPSHOT,
        ))?);
        let roster = crate::play::Roster::default();
        let open = || {
            let (mut world, executor) = World::open_java(MountedJava::primary(root)?, &settings)?;
            world.registry = Some(registry.clone());
            world.time = Some(crate::play::time::Time::start(
                root, &registry, &world, None,
            )?);
            world.install_ground(
                root,
                registry.clone(),
                settings.drop_settings,
                settings.orb_settings,
            )?;
            Ok::<_, io::Error>((world, executor))
        };
        let pos = ChunkPos::new(-1, 0);
        let origin = [-6.5, 64., 8.5];
        let custom = Tag::String("hello".into());
        let uuid = {
            let (world, executor) = open()?;
            assert!(world.in_place_java());
            let (view, _) = world.watch(pos)?;
            let control = world.live.control(pos).unwrap();
            control.post(crate::tick::Action::Pause).unwrap();
            world.call(pos, |_| ())?;
            world.call(pos, |_| ())?;
            assert!(control.is_frozen());
            world.install_mobs(root, registry.clone(), roster.entities(), &settings, false)?;

            let Command::Summon { entity, pos: at } = CommandSet::all()
                .parse(
                    r#"/summon minecraft:zombie ~ ~ ~ {CustomTag:"hello",Health:12.0f}"#,
                    origin,
                    &registry,
                )
                .unwrap()
            else {
                panic!("expected a summon command");
            };
            let id = world.summon_command(&view, &entity, at)?;
            let mobs = world.mob_snapshot(pos);
            let mob = mobs
                .iter()
                .flat_map(|group| group.iter())
                .find(|mob| mob.id == id)
                .unwrap();
            assert_eq!(mob.health, 12.);
            assert_eq!(mob.save().get("CustomTag"), Some(&custom));
            let Command::Summon { entity, pos: at } = CommandSet::all()
                .parse(
                    r#"/summon minecraft:oak_boat ~1 ~ ~ {CustomBoat:"command",Passengers:[{id:"minecraft:pig",UUID:[I;3,16384,-2147483648,3],CustomRider:17},{id:"minecraft:spider",Passengers:[{id:"minecraft:skeleton",CustomRider:18}]}]}"#,
                    origin,
                    &registry,
                )
                .unwrap()
            else {
                panic!("expected a mounted summon command");
            };
            let boat_id = world.summon_command(&view, &entity, at)?;
            let boats = world.boat_snapshot(pos);
            assert_eq!(boats.len(), 1);
            assert_eq!(boats[0].id, boat_id);
            assert_eq!(boats[0].passengers().len(), 2);
            assert!(world.summon_command(&view, &entity, at).is_err());
            world.save_ground_and_chunks(crate::play::PearlSave::All)?;
            executor.shutdown().unwrap();
            mob.uuid
        };

        let raw = RegionFile::open(root.join("entities"), pos.into())?
            .read(pos)?
            .unwrap();
        let disk = EntityChunk::from_nbt(
            pos,
            nbt::read_file(&raw, nbt::Limits::uncompressed()).map_err(io::Error::other)?,
        )?;
        assert_eq!(disk.entity_count(), 5);
        assert_eq!(disk.entities().len(), 2);
        let boat = disk
            .entities()
            .iter()
            .find(|e| e.id == "minecraft:oak_boat")
            .unwrap();
        assert_eq!(boat.passengers.len(), 2);
        let [pig, spider] = boat.passengers.as_slice() else {
            unreachable!()
        };
        assert_eq!(pig.id, "minecraft:pig");
        assert_eq!(spider.passengers[0].id, "minecraft:skeleton");
        assert_eq!(
            disk.record_nbt(boat.uuid).unwrap().get("CustomBoat"),
            Some(&Tag::String("command".into()))
        );
        assert_eq!(
            disk.record_nbt(pig.uuid).unwrap().get("CustomRider"),
            Some(&Tag::Int(17))
        );
        assert_eq!(
            disk.record_nbt(spider.passengers[0].uuid)
                .unwrap()
                .get("CustomRider"),
            Some(&Tag::Int(18))
        );
        let saved = disk.record_nbt(uuid).unwrap();
        assert_eq!(saved.get("Health"), Some(&Tag::Float(12_f32.to_bits())));
        assert_eq!(saved.get("CustomTag"), Some(&custom));
        let (world, executor) = open()?;
        world.install_mobs(root, registry.clone(), roster.entities(), &settings, false)?;
        let mobs = world.mob_snapshot(pos);
        let mob = mobs
            .iter()
            .flat_map(|group| group.iter())
            .find(|mob| mob.uuid == uuid)
            .unwrap();
        assert_eq!(mob.health, 12.);
        assert_eq!(mob.save().get("CustomTag"), Some(&custom));
        let world = Arc::new(world);
        world.bind_projectile_gateways();
        let vehicles = world.boat_snapshot(pos);
        assert_eq!(vehicles.len(), 1);
        assert_eq!(vehicles[0].uuid, boat.uuid);
        assert_eq!(vehicles[0].passengers().len(), 2);
        world.save_ground_and_chunks(crate::play::PearlSave::All)?;
        assert!(!root.join("rustolia.mobs.dat").exists());
        executor.shutdown().unwrap();
        Ok(())
    }

    #[test]
    #[ignore = "requires the terrain and registry snapshots"]
    fn mounted_java_generates_streams_and_checkpoints_missing_anvil_chunks() -> io::Result<()> {
        const SEED: i64 = 8675309;
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("java_world");
        fs::create_dir(&root)?;
        let region = root.join("region");
        fs::rename(crate::play::world::tests::java_world(&root), &region)?;
        for folder in ["DIM-1", "DIM1"] {
            fs::create_dir(root.join(folder))?;
        }
        let level_path = root.join("level.dat");
        let metadata = LevelSave::inspect(&root)?.metadata;
        let mut fields = metadata.fields().clone();
        fields.insert("foreign_level", Tag::Long(26));
        fields.insert(
            "WorldGenSettings",
            Tag::Compound(
                [
                    ("seed", Tag::Long(SEED)),
                    ("generate_features", Tag::Byte(0)),
                ]
                .into_iter()
                .collect(),
            ),
        );
        let metadata = level::LevelMetadata::from_nbt(
            [("Data", Tag::Compound(fields))].into_iter().collect(),
        )?;
        fs::remove_file(&level_path)?;
        metadata.write_new(&level_path)?;
        let level_bytes = fs::read(&level_path)?;
        let lock_path = root.join("session.lock");
        fs::write(&lock_path, "☃")?;
        let lock = fs::read(&lock_path)?;

        let existing = ChunkPos::new(0, 0);
        let original = BlockState::new("minecraft:diamond_block");
        let mut chunk = storage::flat_chunk(existing);
        chunk
            .set_block(0, 64, 0, original.clone())
            .map_err(io::Error::other)?;
        chunk
            .set_block(1, 64, 0, BlockState::new("minecraft:ender_chest"))
            .map_err(io::Error::other)?;
        assert!(chunk.set_ender_chest(1, 64, 0)?);
        let mut fields = chunk.into_nbt();
        fields.insert("foreign_chunk", Tag::Long(9876));
        let Some(Tag::List(entities)) = fields.get_mut("block_entities") else {
            panic!("expected the ender chest entity");
        };
        let [Tag::Compound(chest)] = entities.as_mut_slice() else {
            panic!("expected exactly one block entity");
        };
        chest.insert("foreign_block_entity", Tag::Int(26));
        write_record(&region, existing, &fields)?;

        let proto = ChunkPos::new(1, 0);
        let mut partial = storage::flat_chunk(proto).into_nbt();
        partial.insert("Status", Tag::String("minecraft:biomes".into()));
        write_record(&region, proto, &partial)?;
        let existing_bytes = RegionFile::open(&region, existing.into())?.read(existing)?;

        let settings = PlaySettings::default();
        let boot = || World::open_java(MountedJava::primary(&root)?, &settings);
        let (world, executor) = boot()?;
        let world = Arc::new(world);
        assert!(world.in_place_java());
        let generator = world.save.generator().unwrap();
        assert_eq!(generator.seed(), SEED);
        assert!(!generator.has_structures());
        let origin = [0, 64, 0];
        let biome = generator.generated_biome(origin)?;
        let commands = crate::play::game::command::available(&world, Some(4), true);
        let crate::commands::Command::LocateBiome { biome, origin } = commands
            .parse(
                &format!("/locate biome {biome}"),
                origin.map(f64::from),
                world.registry.as_deref().unwrap(),
            )
            .unwrap()
        else {
            panic!("expected locate biome");
        };
        crate::play::game::command::locate::biome::console(&world, biome, origin)?;
        let (view, columns) = world.watch(existing)?;
        assert_eq!(view.block([0, 64, 0]), Some(original.clone()));
        let loaded = columns
            .iter()
            .find(|chunk| chunk.pos() == existing)
            .unwrap()
            .to_nbt();
        assert_eq!(loaded.get("foreign_chunk"), fields.get("foreign_chunk"));
        assert_eq!(loaded.get("block_entities"), fields.get("block_entities"));
        let resumed = columns.iter().find(|c| c.pos() == proto).unwrap();
        assert!(*resumed.status() == "minecraft:full");
        assert!(*resumed.biome(16, 64, 0).unwrap() == "minecraft:plains");
        assert!(*resumed.block(16, -64, 0).unwrap().name() != "minecraft:air");
        assert!(world.set_block(&view, [16, 64, 0], original.clone())?);
        world.save_chunks()?;
        let completed = world.save.read_disk_chunk(proto)?.unwrap();
        assert!(*completed.status() == "minecraft:full");
        assert_eq!(completed.block(16, 64, 0), Some(&original));
        drop(view);

        let fresh = ChunkPos::new(42, 10);
        let fresh_file = region.join(RegionPos::from(fresh).name());
        let position = [fresh.x * 16, 319, fresh.z * 16];
        assert_eq!(
            *world.spread_chunk(fresh)?.unwrap().status(),
            "minecraft:full"
        );
        let job = world.request_terrain(fresh, vec![fresh], true)?.unwrap();
        let deadline = Instant::now() + Duration::from_secs(120);
        let streamed = loop {
            if let Some(streamed) = job.poll()? {
                break streamed;
            }
            assert!(Instant::now() < deadline, "terrain stream timed out");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(streamed.len(), 1);
        assert_eq!(streamed[0].pos, fresh);
        assert!(!streamed[0].payload(&world, false)?.is_empty());

        let (view, columns) = world.watch(fresh)?;
        let chunk = columns.iter().find(|chunk| chunk.pos() == fresh).unwrap();
        assert_eq!(chunk.data_version(), DATA_VERSION);
        assert_ne!(
            *chunk.block(position[0], -64, position[2]).unwrap().name(),
            "minecraft:air"
        );
        let lights = crate::lighting::compute(
            columns.iter().map(AsRef::as_ref),
            world.registry.as_deref().unwrap(),
            world.dimension().sections(),
            world.dimension().skylight(),
        )?;
        let mut lit = (**chunk).clone();
        lights
            .into_iter()
            .find(|light| light.pos() == fresh)
            .unwrap()
            .apply(&mut lit)?;
        assert_eq!(
            lit.sky_light(position[0], position[1], position[2]),
            Some(15)
        );
        assert!(!fresh_file.exists());

        // Exercise deferred owner edits so the checkpoint performs the first write.
        let dirty = world.dirty.clone();
        world.call(fresh, move |chunks| {
            let loaded = chunks.get_mut(&fresh).unwrap();
            let mut edited = (**loaded.chunk.read().unwrap()).clone();
            edited
                .set_block(
                    position[0],
                    position[1],
                    position[2],
                    BlockState::new("minecraft:emerald_block"),
                )
                .unwrap();
            loaded.replace(Arc::new(edited));
            dirty.mark(fresh, loaded);
        })?;
        world.save_chunks()?;
        let saved = RegionFile::open(&region, fresh.into())?
            .read_chunk(fresh)?
            .unwrap();
        assert_eq!(*saved.status(), "minecraft:full");
        assert_eq!(
            *saved
                .block(position[0], position[1], position[2])
                .unwrap()
                .name(),
            "minecraft:emerald_block"
        );
        assert!(world.set_block(&view, position, original.clone())?);
        world.save_chunks()?;

        // A record appearing after generation must defeat the absent-slot baseline.
        let conflict = ChunkPos::new(fresh.x + 1, fresh.z);
        write_record(&region, conflict, &storage::flat_chunk(conflict).into_nbt())?;
        assert!(
            world
                .set_block(
                    &view,
                    [conflict.x * 16, 319, conflict.z * 16],
                    original.clone()
                )
                .is_err()
        );
        assert_eq!(RegionFile::open(&region, existing.into())?.read(existing)?, existing_bytes);
        drop(view);
        drop(streamed);
        world.stop_streaming()?;
        executor.shutdown().unwrap();
        drop(world);

        let (world, executor) = boot()?;
        let (view, _) = world.watch(fresh)?;
        assert_eq!(view.block(position), Some(original.clone()));
        let (old, columns) = world.watch(existing)?;
        assert_eq!(old.block([0, 64, 0]), Some(original));
        let reloaded = columns
            .iter()
            .find(|chunk| chunk.pos() == existing)
            .unwrap()
            .to_nbt();
        assert_eq!(reloaded.get("foreign_chunk"), fields.get("foreign_chunk"));
        assert_eq!(reloaded.get("block_entities"), fields.get("block_entities"));
        assert_eq!(fs::read(&level_path)?, level_bytes);
        assert_eq!(fs::read(&lock_path)?, lock);
        drop((view, old));
        for (id, folder) in [
            (BuiltinDimension::Nether, "DIM-1"),
            (BuiltinDimension::End, "DIM1"),
        ] {
            let (child, executor, path) = world.open_java_dimension(&settings, id)?.unwrap();
            assert_eq!(path, root.join(folder));
            assert_eq!(child.seed(), Some(SEED));
            let generator = child.save.generator().unwrap();
            assert_eq!(generator.dimension(), id);
            assert!(!generator.has_structures());
            let center = ChunkPos::new(0, 0);
            let (view, _) = child.watch(center)?;
            let at = [0, id.build_range().end - 1, 0];
            assert!(child.set_block(&view, at, BlockState::new("minecraft:diamond_block"))?);
            child.save_chunks()?;
            let disk = RegionFile::open(path.join("region"), center.into())?
                .read_chunk(center)?
                .unwrap();
            assert_eq!(disk.min_section_y(), id.min_section());
            assert_eq!(*disk.status(), "minecraft:full");
            assert_eq!(
                *disk.block(at[0], at[1], at[2]).unwrap().name(),
                "minecraft:diamond_block"
            );
            drop(view);
            executor.shutdown().unwrap();
        }
        executor.shutdown().unwrap();
        Ok(())
    }
}
