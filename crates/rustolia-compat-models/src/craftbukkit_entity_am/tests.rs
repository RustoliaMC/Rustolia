use std::collections::{BTreeMap, HashMap, HashSet};

use super::*;

const WORLD: WorldId = WorldId(1);

struct Record {
    identity: EntityIdentity,
    region: u64,
    properties: HashMap<(ViewKind, &'static str), Value>,
}

#[derive(Default)]
struct TestHost {
    region: u64,
    entities: BTreeMap<EntityHandle, Record>,
    commands: Vec<(EntityHandle, Operation, Vec<Value>)>,
    transactions: usize,
    destinations: Vec<SnapshotDestination>,
}

impl TestHost {
    fn add(&mut self, entity_type: EntityType) -> EntityHandle {
        let view = CraftEntityTypes::projection(entity_type, None).unwrap();
        self.add_view(entity_type, view)
    }

    fn add_view(&mut self, entity_type: EntityType, view: ViewKind) -> EntityHandle {
        let id = EntityHandle(
            self.entities
                .last_key_value()
                .map_or(1, |(last, _)| last.0 + 1),
        );
        self.entities.insert(
            id,
            Record {
                identity: EntityIdentity {
                    entity_type,
                    view,
                    world: WORLD,
                    generation: false,
                },
                region: self.region,
                properties: HashMap::new(),
            },
        );
        id
    }

    fn store(&mut self, id: EntityHandle, view: ViewKind, getter: &'static str, value: Value) {
        self.entities
            .get_mut(&id)
            .unwrap()
            .properties
            .insert((view, getter), value);
    }

    fn owned(&self, id: EntityHandle) -> EntityResult<&Record> {
        let record = self
            .entities
            .get(&id)
            .ok_or(EntityError::InvalidHandle(id))?;
        if record.region == self.region {
            Ok(record)
        } else {
            Err(EntityError::WrongRegion(id))
        }
    }
}

struct Access<'a> {
    host: &'a mut TestHost,
    id: EntityHandle,
}

impl EntityHost for TestHost {
    fn with_entity<R>(
        &mut self,
        id: EntityHandle,
        access: impl FnOnce(&mut dyn EntityAccess) -> EntityResult<R>,
    ) -> EntityResult<R> {
        self.owned(id)?;
        self.transactions += 1;
        access(&mut Access { host: self, id })
    }
}

impl EntityAccess for Access<'_> {
    fn identity(&self) -> EntityIdentity {
        self.host.entities[&self.id].identity
    }

    fn related(&mut self, handle: EntityHandle) -> EntityResult<EntityIdentity> {
        Ok(self.host.owned(handle)?.identity)
    }

    fn with_related(
        &mut self,
        id: EntityHandle,
        action: &mut dyn FnMut(&mut dyn EntityAccess) -> EntityResult<Value>,
    ) -> EntityResult<Value> {
        self.host.owned(id)?;
        action(&mut Access {
            host: self.host,
            id,
        })
    }

    fn invoke(&mut self, op: Operation, args: &[Value]) -> EntityResult<Value> {
        self.host.commands.push((self.id, op, args.to_vec()));
        let record = self.host.entities.get_mut(&self.id).unwrap();
        if args.is_empty()
            && let Some(result) = record.properties.get(&(op.owner, op.method))
        {
            return Ok(result.clone());
        }

        let getter = match (op.owner, op.method) {
            (ViewKind::CraftAgeable, "set_age") => "get_age",
            (ViewKind::CraftCow, "set_variant") => "get_variant",
            (ViewKind::CraftLivingEntity, "set_health") => "get_health",
            (ViewKind::CraftLivingEntity, "set_remaining_air") => "get_remaining_air",
            (ViewKind::CraftDisplay, "set_teleport_duration") => "get_teleport_duration",
            (ViewKind::CraftDisplay, "set_interpolation_duration") => "get_interpolation_duration",
            (ViewKind::CraftDisplay, "set_brightness") => "get_brightness",
            (ViewKind::CraftAbstractCubeMob, "set_size") => "get_size",
            (ViewKind::CraftAbstractHorse, "set_domestication") => "get_domestication",
            (ViewKind::CraftAreaEffectCloud, "set_radius") => "get_radius",
            (ViewKind::CraftCreeper, "set_fuse_ticks") => "get_fuse_ticks",
            (ViewKind::CraftAbstractHorse, "set_eating_grass") => "is_eating_grass",
            (ViewKind::CraftMinecartFurnace, "set_fuel") => "get_fuel",
            (ViewKind::CraftMinecartCommand, "set_command") => "get_command",
            (ViewKind::CraftArmorStand, "set_head_rotations") => "get_head_rotations",
            (ViewKind::CraftArmorStand, "set_disabled_slots_mask") => "get_disabled_slots_mask",
            (ViewKind::CraftMinecartMobSpawner, "set_max_spawn_delay") => "get_max_spawn_delay",
            (ViewKind::CraftFishHook, "set_min_wait_time") => "get_min_wait_time",
            (ViewKind::CraftFishHook, "set_wait_time_range") => {
                record
                    .properties
                    .insert((op.owner, "get_min_wait_time"), args[0].clone());
                record
                    .properties
                    .insert((op.owner, "get_max_wait_time"), args[1].clone());
                return Ok(Value::Unit);
            }
            (ViewKind::CraftEnderSignal, "set_target_location_with_update")
            | (ViewKind::AbstractProjectile, "hit_entity")
            | (ViewKind::CraftAllay, "start_dancing_at")
            | (ViewKind::CraftHumanEntity, "wakeup") => return Ok(Value::Unit),
            _ => return Err(EntityError::Host(format!("Missing test operation: {op:?}"))),
        };
        record
            .properties
            .insert((op.owner, getter), args[0].clone());
        Ok(Value::Unit)
    }
}

impl EntitySpawnHost for TestHost {
    fn create_entity(
        &mut self,
        entry: &EntityTypeData,
        spawn: SpawnData,
    ) -> EntityResult<EntityHandle> {
        let handle = self.add(entry.entity_type);
        self.entities.get_mut(&handle).unwrap().identity.world = spawn.world;
        Ok(handle)
    }
}

impl SnapshotHost for TestHost {
    fn restore_snapshot(
        &mut self,
        snapshot: &CraftEntitySnapshot,
        destination: SnapshotDestination,
    ) -> EntityResult<Option<EntityHandle>> {
        self.destinations.push(destination);
        Ok(Some(self.add(snapshot.entity_type())))
    }
}

fn location(world: Option<WorldId>) -> Location {
    Location {
        world,
        position: Vec3 {
            x: 1.0,
            y: 64.0,
            z: 2.0,
        },
        yaw: 12.0,
        pitch: 30.0,
    }
}

fn argument<T: std::fmt::Debug>(result: EntityResult<T>) {
    assert!(
        matches!(result, Err(EntityError::IllegalArgument(_))),
        "{result:?}"
    );
}

#[test]
fn all_75_inventory_descriptors_are_ordered_and_unique() {
    let names = SOURCE_VIEWS.map(ViewKind::java_class);
    assert_eq!(names.first(), Some(&"AbstractProjectile"));
    assert_eq!(names.last(), Some(&"CraftMinecartRideable"));
    assert!(names.windows(2).all(|pair| pair[0] < pair[1]));
    // The inventory row basenames, including the three utility sources.
    let fingerprint = names
        .iter()
        .flat_map(|name| name.bytes().chain(b".java\n".iter().copied()))
        .fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
    assert_eq!(fingerprint, INVENTORY_FINGERPRINT);
    let utilities = [
        ViewKind::CraftEntityFactory,
        ViewKind::CraftEntitySnapshot,
        ViewKind::CraftEntityTypes,
    ];
    let mut host = TestHost::default();
    for class in SOURCE_VIEWS {
        if utilities.contains(&class) {
            assert!(class.parent().is_none());
        } else if class == ViewKind::CraftEnemy {
            assert!(ViewKind::CraftMagmaCube.is_a(class));
            assert!(!ViewKind::CraftCow.is_a(class));
        } else {
            let id = host.add_view(EntityType::Unknown, class);
            assert_eq!(
                CraftEntity::attach(&mut host, id)
                    .unwrap()
                    .identity(&mut host)
                    .unwrap()
                    .view,
                class
            );
        }
    }
}

#[test]
fn bukkit_type_registration_and_inheritance() {
    let mut types = HashSet::new();
    let mut interfaces = HashSet::new();
    let mut host = TestHost::default();
    assert_eq!(ENTITY_TYPES.len(), 161);
    for entry in ENTITY_TYPES {
        assert!(types.insert(entry.entity_type));
        assert!(interfaces.insert(entry.bukkit_class));
        assert_eq!(
            EntityType::from_key(entry.entity_type.key().unwrap()),
            Some(entry.entity_type)
        );
        assert_eq!(CraftEntityTypes::by_type(entry.entity_type), Some(entry));
        assert_eq!(
            CraftEntityTypes::by_bukkit_class(entry.bukkit_class),
            Some(entry)
        );
        assert!(entry.view.implements(entry.bukkit_class));
        let id = host.add(entry.entity_type);
        assert_eq!(
            CraftEntity::attach(&mut host, id)
                .unwrap()
                .get_type(&mut host)
                .unwrap(),
            entry.entity_type
        );
    }
    assert_eq!(
        CraftEntityTypes::projection(EntityType::EnderDragon, Some(EntityType::EnderDragon)),
        Some(ViewKind::CraftEnderDragonPart)
    );
    assert!(ViewKind::CraftBambooChestRaft.is_a(ViewKind::CraftChestBoat));
    assert!(ViewKind::CraftCod.implements("PaperBucketable"));
    assert!(ViewKind::CraftMinecartHopper.implements("PaperLootableEntityInventory"));
    assert_eq!(CraftEntityTypes::by_bukkit_class("Minecart"), None);
    assert_eq!(EntityType::from_key("mod:cow"), None);
}

#[test]
fn guarded_views_see_live_state_and_migration() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::Cow);
    let cow = CraftCow::attach(&mut host, id).unwrap();
    let another = CraftCow::attach(&mut host, id).unwrap();
    let ageable = cow.project::<class::CraftAgeable>(&mut host).unwrap();
    cow.set_variant(&mut host, Value::Text("minecraft:cold".into()))
        .unwrap();
    assert_eq!(
        another.get_variant(&mut host).unwrap(),
        Value::Text("minecraft:cold".into())
    );
    host.store(
        id,
        ViewKind::CraftCow,
        "get_variant",
        Value::Text("minecraft:warm".into()),
    );
    assert_eq!(
        cow.get_variant(&mut host).unwrap(),
        Value::Text("minecraft:warm".into())
    );
    ageable.set_breed(&mut host, true).unwrap();
    assert!(ageable.can_breed(&mut host).unwrap());
    assert!(matches!(
        CraftFox::attach(&mut host, id),
        Err(EntityError::WrongView { .. })
    ));
    assert_eq!(
        CraftCow::attach(&mut host, EntityHandle(0)),
        Err(EntityError::InvalidHandle(EntityHandle(0)))
    );
    host.entities.get_mut(&id).unwrap().region = 1;
    assert_eq!(
        cow.get_variant(&mut host),
        Err(EntityError::WrongRegion(id))
    );
    assert_eq!(
        ageable.set_age(&mut host, 5),
        Err(EntityError::WrongRegion(id))
    );
    host.region = 1;
    ageable.set_age(&mut host, 5).unwrap();
    assert!(!ageable.can_breed(&mut host).unwrap());
    host.entities.remove(&id);
    assert_eq!(
        cow.get_variant(&mut host),
        Err(EntityError::InvalidHandle(id))
    );
}

#[test]
fn living_health_and_unclamped_air() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::Horse);
    let view = CraftLivingEntity::attach(&mut host, id).unwrap();
    host.store(
        id,
        ViewKind::CraftLivingEntity,
        "get_max_health",
        Value::Double(20.0),
    );
    host.store(
        id,
        ViewKind::CraftLivingEntity,
        "get_health",
        Value::Double(40.0),
    );
    assert_eq!(view.get_health(&mut host).unwrap(), 20.0);
    let before = host.transactions;
    argument(view.set_health(&mut host, 21.0));
    assert_eq!(host.transactions, before + 1);
    assert_eq!(host.commands.last().unwrap().1.method, "get_max_health");
    argument(view.set_health(&mut host, f64::NAN));
    argument(view.set_absorption_amount(&mut host, f64::INFINITY));
    view.set_health(&mut host, 7.25).unwrap();
    assert_eq!(view.get_health(&mut host).unwrap(), 7.25);
    for supply in [i32::MIN, i32::MAX] {
        view.set_remaining_air(&mut host, supply).unwrap();
        assert_eq!(view.get_remaining_air(&mut host).unwrap(), supply);
    }
}

#[test]
fn animal_properties_and_bounds() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::Donkey);
    let horse = CraftAbstractHorse::attach(&mut host, id).unwrap();
    host.store(
        id,
        ViewKind::CraftAbstractHorse,
        "get_max_domestication",
        Value::Int(100),
    );
    assert_eq!(
        CraftDonkey::attach(&mut host, id)
            .unwrap()
            .get_variant(&mut host)
            .unwrap(),
        HorseVariant::Donkey
    );
    argument(horse.set_domestication(&mut host, 101));
    argument(horse.set_max_domestication(&mut host, 0));
    argument(horse.set_jump_strength(&mut host, f64::NAN));
    horse.set_domestication(&mut host, 100).unwrap();
    assert_eq!(horse.get_domestication(&mut host).unwrap(), 100);
    horse.set_eating_haystack(&mut host, true).unwrap();
    assert!(horse.is_eating_grass(&mut host).unwrap());
    let animals = horse.project::<class::CraftAnimals>(&mut host).unwrap();
    argument(animals.set_love_mode_ticks(&mut host, -1));

    let id = host.add(EntityType::MagmaCube);
    let cube = CraftAbstractCubeMob::attach(&mut host, id).unwrap();
    cube.set_size(&mut host, i32::MAX).unwrap();
    assert_eq!(cube.get_size(&mut host).unwrap(), 127);
    cube.set_size(&mut host, i32::MIN).unwrap();
    assert_eq!(cube.get_size(&mut host).unwrap(), 1);
}

#[test]
fn armor_stand_slot_masks_and_dispatch() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::ArmorStand);
    let armor = CraftArmorStand::attach(&mut host, id).unwrap();
    host.store(id, ViewKind::CraftArmorStand, "has_arms", Value::Bool(true));
    armor
        .set_disabled_slots(&mut host, vec![EquipmentSlot::Head, EquipmentSlot::OffHand])
        .unwrap();
    assert_eq!(
        armor.get_disabled_slots(&mut host).unwrap(),
        vec![EquipmentSlot::Head]
    );
    assert!(
        armor
            .has_equipment_lock(&mut host, EquipmentSlot::Head, EquipmentLock::Adding)
            .unwrap()
    );
    armor
        .remove_equipment_lock(&mut host, EquipmentSlot::Head, EquipmentLock::Adding)
        .unwrap();
    assert!(
        !armor
            .has_equipment_lock(&mut host, EquipmentSlot::Head, EquipmentLock::Adding)
            .unwrap()
    );
    assert!(
        armor
            .is_slot_disabled(&mut host, EquipmentSlot::Head)
            .unwrap()
    );
    argument(armor.set_item(&mut host, EquipmentSlot::Body, Value::Null));
    host.store(
        id,
        ViewKind::CraftArmorStand,
        "has_arms",
        Value::Bool(false),
    );
    assert!(
        armor
            .is_slot_disabled(&mut host, EquipmentSlot::Hand)
            .unwrap()
    );
}

#[test]
fn display_durations_and_derived_view() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::BlockDisplay);
    let block = CraftBlockDisplay::attach(&mut host, id).unwrap();
    let display = block.project::<class::CraftDisplay>(&mut host).unwrap();
    for ticks in [-1, 60, i32::MAX] {
        argument(display.set_teleport_duration(&mut host, ticks));
    }
    display.set_teleport_duration(&mut host, 59).unwrap();
    display.set_interpolation_duration(&mut host, -5).unwrap();
    assert_eq!(display.get_teleport_duration(&mut host).unwrap(), 59);
    assert_eq!(display.get_interpolation_duration(&mut host).unwrap(), -5);
    let brightness = Brightness::new(9, 13).unwrap();
    display.set_brightness(&mut host, Some(brightness)).unwrap();
    assert_eq!(display.get_brightness(&mut host).unwrap(), Some(brightness));
    display.set_brightness(&mut host, None).unwrap();
    assert_eq!(display.get_brightness(&mut host).unwrap(), None);
    argument(Brightness::new(16, 0));
}

#[test]
fn minecart_specific_contracts() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::FurnaceMinecart);
    let furnace = CraftMinecartFurnace::attach(&mut host, id).unwrap();
    furnace.set_fuel(&mut host, i32::MAX).unwrap();
    assert_eq!(furnace.get_fuel(&mut host).unwrap(), i32::MAX);
    argument(furnace.set_fuel(&mut host, -1));
    furnace
        .project::<class::CraftMinecart>(&mut host)
        .unwrap()
        .set_max_speed(&mut host, -1.0)
        .unwrap();

    let id = host.add(EntityType::HopperMinecart);
    let hopper = CraftMinecartHopper::attach(&mut host, id).unwrap();
    assert!(matches!(
        hopper.set_pickup_cooldown(&mut host, 3),
        Err(EntityError::Unsupported(_))
    ));

    let id = host.add(EntityType::CommandBlockMinecart);
    let command = CraftMinecartCommand::attach(&mut host, id).unwrap();
    command.set_command(&mut host, None).unwrap();
    assert_eq!(command.get_command(&mut host).unwrap(), "");
    assert!(command.is_op(&mut host).unwrap());
    assert!(matches!(
        command.set_op(&mut host, false),
        Err(EntityError::Unsupported(_))
    ));

    let id = host.add(EntityType::SpawnerMinecart);
    let spawner = CraftMinecartMobSpawner::attach(&mut host, id).unwrap();
    host.store(
        id,
        ViewKind::CraftMinecartMobSpawner,
        "get_min_spawn_delay",
        Value::Int(200),
    );
    argument(spawner.set_max_spawn_delay(&mut host, 199));
    spawner.set_max_spawn_delay(&mut host, 200).unwrap();
    argument(spawner.set_min_spawn_delay(&mut host, 201));
    argument(spawner.set_spawned_type(&mut host, Some(EntityType::Unknown)));
}

#[test]
fn human_world_sleep_and_equipment_guards() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::Player);
    let human = CraftHumanEntity::attach(&mut host, id).unwrap();
    argument(human.sleep(&mut host, location(None), false));
    argument(human.sleep(&mut host, location(Some(WorldId(2))), true));
    argument(human.start_riptide_attack(&mut host, 0, 1.0, Value::Null));
    assert!(
        !human
            .can_use_equipment_slot(&mut host, EquipmentSlot::Saddle)
            .unwrap()
    );
    host.store(
        id,
        ViewKind::CraftLivingEntity,
        "is_sleeping",
        Value::Bool(false),
    );
    assert!(matches!(
        human.wakeup(&mut host, false),
        Err(EntityError::IllegalState(_))
    ));
    host.store(
        id,
        ViewKind::CraftLivingEntity,
        "is_sleeping",
        Value::Bool(true),
    );
    human.wakeup(&mut host, false).unwrap();
}

#[test]
fn projectile_rules_and_related_region_guard() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::Egg);
    let egg = AbstractProjectile::attach(&mut host, id).unwrap();
    egg.set_bounce(&mut host, true).unwrap();
    assert!(!egg.does_bounce(&mut host).unwrap());
    let other = host.add(EntityType::Cow);
    egg.hit_entity(&mut host, other).unwrap();
    host.entities.get_mut(&other).unwrap().region = 1;
    let before = host.commands.len();
    assert_eq!(
        egg.hit_entity(&mut host, other),
        Err(EntityError::WrongRegion(other))
    );
    assert_eq!(host.commands.len(), before);

    let id = host.add(EntityType::EyeOfEnder);
    let eye = CraftEnderSignal::attach(&mut host, id).unwrap();
    argument(eye.set_target_location(&mut host, location(Some(WorldId(2)))));
    eye.set_target_location(&mut host, location(Some(WORLD)))
        .unwrap();
    assert_eq!(host.commands.last().unwrap().2[1], Value::Bool(true));

    let id = host.add(EntityType::AreaEffectCloud);
    let cloud = CraftAreaEffectCloud::attach(&mut host, id).unwrap();
    cloud.set_radius(&mut host, 99.0).unwrap();
    assert_eq!(cloud.get_radius(&mut host).unwrap(), 32.0);
}

#[test]
fn fishing_range_updates_and_checks_share_a_transaction() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::FishingBobber);
    let hook = CraftFishHook::attach(&mut host, id).unwrap();
    hook.set_wait_time_range(&mut host, 10, 20).unwrap();
    let before = host.transactions;
    argument(hook.set_min_wait_time(&mut host, 25));
    assert_eq!(host.transactions, before + 1);
    assert_eq!(hook.get_min_wait_time(&mut host).unwrap(), 10);
    hook.set_min_wait_time(&mut host, 20).unwrap();
    assert_eq!(hook.get_min_wait_time(&mut host).unwrap(), 20);
    argument(hook.set_lure_angle(&mut host, f32::NAN, 1.0));
    argument(hook.retrieve(&mut host, EquipmentSlot::Head));
}

#[test]
fn creeper_and_ghast_explosion_bounds() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::Creeper);
    let creeper = CraftCreeper::attach(&mut host, id).unwrap();
    host.store(
        id,
        ViewKind::CraftCreeper,
        "get_max_fuse_ticks",
        Value::Int(30),
    );
    argument(creeper.set_fuse_ticks(&mut host, 31));
    argument(creeper.set_max_fuse_ticks(&mut host, -1));
    argument(creeper.set_explosion_radius(&mut host, -1));
    creeper.set_fuse_ticks(&mut host, 30).unwrap();
    let id = host.add(EntityType::Ghast);
    let ghast = CraftGhast::attach(&mut host, id).unwrap();
    argument(ghast.set_explosion_power(&mut host, 128));
}

#[test]
fn spawn_rules_distinguish_generation_and_no_factory() {
    let mut host = TestHost::default();
    let generation = SpawnData {
        world: WORLD,
        location: location(Some(WORLD)),
        randomize_data: false,
        normal_world: false,
    };
    argument(CraftEntityTypes::create(
        &mut host,
        EntityType::EnderDragon,
        generation,
    ));
    argument(CraftEntityTypes::create(
        &mut host,
        EntityType::FishingBobber,
        generation,
    ));
    let data = SpawnData {
        normal_world: true,
        ..generation
    };
    let dragon = CraftEntityTypes::create(&mut host, EntityType::EnderDragon, data).unwrap();
    assert_eq!(
        dragon.identity(&mut host).unwrap().view,
        ViewKind::CraftEnderDragon
    );
}

#[test]
fn snapshot_capture_is_detached_and_restore_has_two_modes() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::Cow);
    let original = Compound::from([("id".into(), Value::Text("minecraft:cow".into()))]);
    host.store(
        id,
        ViewKind::CraftEntitySnapshot,
        "save_as_passenger",
        Value::Record(original.clone()),
    );
    let snapshot = CraftEntitySnapshot::capture(&mut host, id)
        .unwrap()
        .unwrap();
    host.store(
        id,
        ViewKind::CraftEntitySnapshot,
        "save_as_passenger",
        Value::Null,
    );
    assert_eq!(CraftEntitySnapshot::capture(&mut host, id).unwrap(), None);
    assert_eq!(snapshot.data(), &original);
    assert_eq!(snapshot.entity_type(), EntityType::Cow);
    argument(snapshot.create_at(&mut host, location(None)));
    let detached = snapshot.create_in_world(&mut host, WORLD).unwrap();
    assert_ne!(detached.handle(), id);
    let at = location(Some(WORLD));
    snapshot.create_at(&mut host, at).unwrap();
    assert_eq!(
        host.destinations,
        [
            SnapshotDestination::World(WORLD),
            SnapshotDestination::Location {
                world: WORLD,
                position: at.position
            },
        ]
    );
}

#[test]
fn host_response_type_errors_are_reported() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::FurnaceMinecart);
    let cart = CraftMinecartFurnace::attach(&mut host, id).unwrap();
    host.store(
        id,
        ViewKind::CraftMinecartFurnace,
        "get_fuel",
        Value::Text("wrong wire type".into()),
    );
    assert_eq!(
        cart.get_fuel(&mut host),
        Err(EntityError::InvalidResponse(Operation {
            owner: ViewKind::CraftMinecartFurnace,
            method: "get_fuel",
        }))
    );
}

const INVENTORY_FINGERPRINT: u64 = 0xaf858d76eb07fc8b;

#[test]
fn dragon_part_forwards_health_to_parent_in_same_region() {
    let mut host = TestHost::default();
    let dragon = host.add(EntityType::EnderDragon);
    let id = host.add_view(EntityType::EnderDragon, ViewKind::CraftEnderDragonPart);
    host.store(
        id,
        ViewKind::CraftComplexPart,
        "get_parent",
        Value::Entity(dragon),
    );
    host.store(
        dragon,
        ViewKind::CraftLivingEntity,
        "get_max_health",
        Value::Double(200.0),
    );
    let part = CraftEnderDragonPart::attach(&mut host, id).unwrap();
    part.set_health(&mut host, 11.0).unwrap();
    let parent = CraftLivingEntity::attach(&mut host, dragon).unwrap();
    assert_eq!(parent.get_health(&mut host).unwrap(), 11.0);
    argument(part.set_health(&mut host, 201.0));
    host.entities.get_mut(&dragon).unwrap().region = 3;
    assert_eq!(
        part.get_health(&mut host),
        Err(EntityError::WrongRegion(dragon))
    );
}

#[test]
fn armor_stand_pose_and_rotation_units_share_the_same_storage() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::ArmorStand);
    let stand = CraftArmorStand::attach(&mut host, id).unwrap();
    let radians = Vec3 {
        x: std::f64::consts::FRAC_PI_2,
        y: f64::INFINITY,
        z: -std::f64::consts::PI,
    };
    stand.set_head_pose(&mut host, radians).unwrap();
    assert_eq!(
        stand.get_head_rotations(&mut host).unwrap(),
        Vec3 {
            x: 90.0,
            y: 0.0,
            z: -180.0
        }
    );
    assert_eq!(
        stand.get_head_pose(&mut host).unwrap(),
        Vec3 { y: 0.0, ..radians }
    );
}

#[test]
fn bamboo_raft_projects_to_boat_and_chest_inventory_views() {
    let mut host = TestHost::default();
    let id = host.add(EntityType::BambooChestRaft);
    let boat = CraftBoat::attach(&mut host, id).unwrap();
    assert_eq!(
        boat.get_boat_type(&mut host).unwrap(),
        Value::Text("bamboo".into())
    );
    assert_eq!(
        boat.get_wood_type(&mut host).unwrap(),
        Value::Text("generic".into())
    );
    assert!(boat.project::<class::CraftChestBoat>(&mut host).is_ok());
}
