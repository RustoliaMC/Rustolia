use std::{
    collections::{BTreeMap, BTreeSet},
    future::{Ready, ready},
};

use super::*;

#[derive(Default)]
struct Host {
    subjects: BTreeMap<EntityHandle, EntityIdentity>,
    fields: BTreeMap<(EntityHandle, &'static str), Value>,
    registries: BTreeSet<(&'static str, NamespacedKey)>,
    member_results: BTreeMap<&'static str, Value>,
    calls: Vec<(EntityHandle, NativeCall, Vec<Value>)>,
    queued: Vec<PlayerTeleportRequest>,
    active_region: Option<u64>,
}

impl Host {
    fn add(&mut self, handle: EntityHandle, class: EntityClass) {
        self.active_region = Some(3);
        self.subjects.insert(
            handle,
            EntityIdentity {
                class: Some(class),
                owner: RegionToken::current(3, 1),
            },
        );
    }

    fn seed(&mut self, handle: EntityHandle, fields: &[(&'static str, Value)]) {
        self.fields.extend(
            fields
                .iter()
                .cloned()
                .map(|(key, value)| ((handle, key), value)),
        );
    }
}

impl EntityHost for Host {
    fn transaction<R>(
        &mut self,
        run: impl FnOnce(&mut dyn EntityAccess) -> Result<R, Error>,
    ) -> Result<R, Error> {
        run(self)
    }
}

impl EntityAccess for Host {
    fn owns_region(&self, owner: RegionToken) -> bool {
        self.active_region == Some(owner.region)
    }

    fn identity(&self, handle: EntityHandle) -> Option<EntityIdentity> {
        self.subjects.get(&handle).copied()
    }

    fn read(&mut self, handle: EntityHandle, field: &'static str) -> Result<Value, Error> {
        self.fields
            .get(&(handle, field))
            .cloned()
            .ok_or(Error::InvalidResult(field))
    }

    fn write(
        &mut self,
        handle: EntityHandle,
        field: &'static str,
        value: Value,
    ) -> Result<(), Error> {
        self.fields.insert((handle, field), value);
        Ok(())
    }

    fn call(
        &mut self,
        handle: EntityHandle,
        call: NativeCall,
        args: &[Value],
    ) -> Result<Value, Error> {
        self.calls.push((handle, call, args.to_vec()));
        let NativeCall::Member(member) = call else {
            return Err(Error::Unsupported("test adapter"));
        };
        match member {
            "increaseMerchantCareer" => {
                let level = self.read(handle, "villagerData.level")?.int()?;
                self.write(handle, "villagerData.level", Value::Int(level + 1))?;
            }
            "setCollarColor" => self.write(handle, "collarColorId", args[0].clone())?,
            "startPersistentAngerTimer" => self.write(handle, "angry", Value::Bool(true))?,
            "stopBeingAngry" => self.write(handle, "angry", Value::Bool(false))?,
            "isAngry" => return self.read(handle, "angry"),
            "getXpNeededForNextLevel" => {
                let level = self.read(handle, "experienceLevel")?.int()?;
                return Ok(Value::Int(if level >= 30 {
                    112 + (level - 30) * 9
                } else if level >= 15 {
                    37 + (level - 15) * 5
                } else {
                    7 + level * 2
                }));
            }
            _ => {}
        }
        Ok(self
            .member_results
            .get(member)
            .cloned()
            .unwrap_or(Value::Unit))
    }

    fn registry_contains(&self, registry: &'static str, key: &NamespacedKey) -> bool {
        self.registries.contains(&(registry, key.clone()))
    }
}

impl PlayerTeleportHost for Host {
    type Completion = Ready<Result<bool, Error>>;

    fn schedule_player_teleport(
        &mut self,
        request: PlayerTeleportRequest,
    ) -> Result<Self::Completion, Error> {
        let id = self
            .identity(request.player)
            .ok_or(Error::InvalidHandle(request.player))?;
        if id.owner != request.owner {
            return Err(Error::StaleOwner(request.player));
        }
        self.queued.push(request);
        Ok(ready(Ok(true)))
    }
}

fn key(path: &str) -> NamespacedKey {
    NamespacedKey::new(path).unwrap()
}

fn invoke(
    view: EntityView,
    host: &mut Host,
    name: &str,
    signature: &[&str],
    args: &[Value],
) -> Value {
    view.invoke(host, name, signature, args).unwrap()
}

#[test]
fn registers_every_inventory_source_and_binds_every_projection() {
    assert_eq!(CANVAS_COMMIT.len(), 40);
    assert_eq!(PAPER_COMMIT.len(), 40);
    assert_eq!(UNMAPPED_SOURCES.len(), 75);
    assert_eq!(UNMAPPED_SOURCES.first(), Some(&"CraftMule.java"));
    assert_eq!(
        UNMAPPED_SOURCES.last(),
        Some(&"memory/CraftMemoryMapper.java")
    );
    assert!(UNMAPPED_SOURCES.windows(2).all(|pair| pair[0] < pair[1]));
    let mut paths = BTreeSet::from([
        "memory/CraftMemoryKey.java",
        "memory/CraftMemoryMapper.java",
    ]);
    let mut entity_types = BTreeSet::new();
    let mut host = Host::default();
    for (index, &class) in EntityClass::ALL.iter().enumerate() {
        let desc = class.descriptor();
        if desc.coverage == Coverage::Unmapped {
            assert!(paths.insert(desc.source), "{}", desc.source);
        }
        let id = EntityHandle(index as u64 + 1);
        host.add(id, class);
        assert_eq!(
            EntityView::bind(&mut host, id, class).unwrap().class(),
            class
        );
        if let Some(key) = desc.entity_type {
            assert!(entity_types.insert(key), "{key}");
            assert_eq!(EntityClass::by_entity_type(key), Some(class));
        } else {
            assert!(!desc.spawnable);
        }
        assert_eq!(desc.ancestors.first(), Some(&desc.parent));
        assert!(!desc.interfaces.is_empty());
    }
    assert_eq!(paths.into_iter().collect::<Vec<_>>(), UNMAPPED_SOURCES);
    assert_eq!(EntityClass::ALL.len(), 96);
    assert_eq!(
        EntityClass::ALL
            .iter()
            .filter(|class| class.descriptor().boat_wood.is_some())
            .count(),
        22
    );
    assert!(!EntityClass::CraftPlayer.descriptor().spawnable);
    assert!(EntityClass::CraftPainting.descriptor().spawnable);
    assert!(EntityClass::CraftAcaciaChestBoat.is_a(EntityClass::CraftVehicle));
    assert!(EntityClass::CraftWolf.is_a(EntityClass::CraftTameableAnimal));
    assert!(EntityClass::CraftPigZombie.is_a(EntityClass::CraftZombie));
    assert!(EntityClass::CraftSalmon.is_a(EntityClass::CraftWaterMob));
}

#[test]
fn method_registry_signatures_are_unique_and_resolvable() {
    let mut methods = BTreeSet::new();
    for method in Method::ALL {
        let args: Vec<_> = method
            .parameters
            .iter()
            .map(|parameter| parameter.java_type)
            .collect();
        assert!(methods.insert((method.class, method.name, args.clone())));
        assert_eq!(method.class.method(method.name, &args), Some(method));
    }
    assert_eq!(methods.len(), 752);
    let chest = EntityClass::CraftBambooChestRaft;
    assert!(chest.method("getInventory", &[]).is_some());
    assert!(chest.method("getBoatType", &[]).is_some());
}

#[test]
fn views_reject_invalid_wrong_type_stale_and_other_thread_handles() {
    let mut host = Host::default();
    let id = EntityHandle(42);
    for invalid in [EntityHandle(0), EntityHandle(99)] {
        assert_eq!(
            CraftWolf::bind(&mut host, invalid),
            Err(Error::InvalidHandle(invalid))
        );
    }
    host.add(id, EntityClass::CraftPigZombie);
    assert!(matches!(
        CraftWolf::bind(&mut host, id),
        Err(Error::WrongClass { .. })
    ));
    let view = CraftZombie::bind(&mut host, id).unwrap().view();
    assert_eq!(
        invoke(view, &mut host, "isConverting", &[], &[]),
        Value::Bool(false)
    );
    let generation = &mut host.subjects.get_mut(&id).unwrap().owner.generation;
    *generation += 1;
    assert_eq!(
        view.invoke(&mut host, "isConverting", &[], &[]),
        Err(Error::StaleOwner(id))
    );
    let view = CraftPigZombie::bind(&mut host, id).unwrap().view();
    host.active_region = Some(9);
    assert_eq!(
        view.invoke(&mut host, "isConverting", &[], &[]),
        Err(Error::WrongRegion(id))
    );
    host.active_region = Some(3);
    let (reply, mut host) =
        std::thread::spawn(move || (view.invoke(&mut host, "isConverting", &[], &[]), host))
            .join()
            .unwrap();
    assert_eq!(reply, Err(Error::WrongThread(id)));
    host.subjects.remove(&id);
    assert_eq!(
        view.invoke(&mut host, "isConverting", &[], &[]),
        Err(Error::InvalidHandle(id))
    );
    assert!(host.calls.is_empty());
}

struct MemoryLookup;

impl MemoryWorlds for MemoryLookup {
    fn world_for_dimension(&self, dimension: &NamespacedKey) -> Option<NamespacedKey> {
        (dimension.as_str() == "minecraft:overworld").then(|| key("server:world"))
    }
    fn dimension_for_world(&self, world: &NamespacedKey) -> Option<NamespacedKey> {
        (world.as_str() == "server:world").then(|| key("minecraft:overworld"))
    }
}

impl MemoryRegistry for MemoryLookup {
    fn minecraft_name(&self, module: MinecraftMemoryKey) -> Option<NamespacedKey> {
        match module.0 {
            2 => Some(key("minecraft:home")),
            3 => Some(key("minecraft:walk_target")),
            _ => None,
        }
    }

    fn minecraft_module(&self, key: &NamespacedKey) -> Option<MinecraftMemoryKey> {
        (2..=3)
            .map(MinecraftMemoryKey)
            .find(|id| self.minecraft_name(*id).as_ref() == Some(key))
    }
}

#[test]
fn memory_keys_map_by_namespaced_registry_identity() {
    let lookup = MemoryLookup;
    let home = CraftMemoryKey::minecraft_to_bukkit(&lookup, Some(MinecraftMemoryKey(2)))
        .unwrap()
        .unwrap();
    assert_eq!(home.kind, MemoryKind::Location);
    assert_eq!(
        CraftMemoryKey::bukkit_to_minecraft(&lookup, Some(&home)),
        Ok(Some(MinecraftMemoryKey(2)))
    );
    assert_eq!(
        CraftMemoryKey::minecraft_to_bukkit(&lookup, Some(MinecraftMemoryKey(3))),
        Ok(None)
    );
    assert!(CraftMemoryKey::minecraft_to_bukkit(&lookup, Some(MinecraftMemoryKey(100))).is_err());
    assert_eq!(CraftMemoryKey::minecraft_to_bukkit(&lookup, None), Ok(None));
    assert_eq!(CraftMemoryKey::bukkit_to_minecraft(&lookup, None), Ok(None));
    let missing = BukkitMemoryKey {
        key: key("example:missing"),
        kind: MemoryKind::Integer,
    };
    assert_eq!(
        CraftMemoryKey::bukkit_to_minecraft(&lookup, Some(&missing)),
        Err(Error::UnregisteredKey(missing.key))
    );
    assert_eq!(NamespacedKey::new("Bad:Key"), Err(Error::InvalidKey));
}

#[test]
fn memory_mapper_round_trips_supported_values_and_world_identity() {
    let lookup = MemoryLookup;
    for value in [
        Value::Int(-1),
        Value::Long(i64::MAX),
        Value::Bool(true),
        Value::Uuid([42; 16]),
    ] {
        let native = CraftMemoryMapper::to_nms(&lookup, &value).unwrap();
        assert_eq!(CraftMemoryMapper::from_nms(&lookup, native), Ok(value));
    }

    let location = Location {
        world: Some(key("server:world")),
        position: [-0.2, 64.9, 12.0],
        yaw: 25.0,
        pitch: 2.0,
    };
    let native = CraftMemoryMapper::to_nms(&lookup, &Value::Location(location.clone())).unwrap();
    assert_eq!(
        native,
        Some(MinecraftMemoryValue::GlobalPos(GlobalPos {
            dimension: key("minecraft:overworld"),
            position: [-1, 64, 12]
        }))
    );
    assert_eq!(
        CraftMemoryMapper::from_nms(&lookup, native),
        Ok(Value::Location(Location::at_block(
            key("server:world"),
            [-1, 64, 12]
        )))
    );
    assert_eq!(
        CraftMemoryMapper::from_nms(
            &lookup,
            Some(MinecraftMemoryValue::GlobalPos(GlobalPos {
                dimension: key("minecraft:the_end"),
                position: [0; 3]
            }))
        ),
        Ok(Value::Null)
    );
    assert_eq!(CraftMemoryMapper::to_nms(&lookup, &Value::Null), Ok(None));
    assert!(CraftMemoryMapper::from_nms(&lookup, None).is_err());
    assert!(CraftMemoryMapper::to_nms(&lookup, &Value::Double(0.0)).is_err());
    assert!(
        CraftMemoryMapper::from_nms(
            &lookup,
            Some(MinecraftMemoryValue::Other(Value::Double(0.0)))
        )
        .is_err()
    );
    assert!(
        CraftMemoryMapper::to_nms(
            &lookup,
            &Value::Location(Location {
                world: None,
                ..location.clone()
            })
        )
        .is_err()
    );
    assert!(
        CraftMemoryMapper::to_nms(
            &lookup,
            &Value::Location(Location {
                position: [f64::NAN, 0.0, 0.0],
                ..location
            })
        )
        .is_err()
    );
    let home = BukkitMemoryKey {
        key: key("minecraft:home"),
        kind: MemoryKind::Location,
    };
    assert_eq!(
        CraftMemoryMapper::to_typed_nms(&lookup, &home, &Value::Int(2)),
        Err(Error::InvalidArgument("memory key value kind"))
    );
}

#[test]
fn villager_validates_profession_level_experience_and_trade_amounts() {
    let mut host = Host::default();
    let id = EntityHandle(1);
    host.add(id, EntityClass::CraftVillager);
    host.seed(id, &[("villagerData.level", Value::Int(2))]);
    let profession = key("minecraft:librarian");
    host.registries
        .insert(("villager_profession", profession.clone()));
    let view = CraftVillager::bind(&mut host, id).unwrap().view();
    assert_eq!(
        invoke(
            view,
            &mut host,
            "setProfession",
            &["Profession"],
            &[Value::Key(profession.clone())]
        ),
        Value::Unit
    );
    assert_eq!(
        invoke(view, &mut host, "getProfession", &[], &[]),
        Value::Key(profession)
    );
    assert!(
        view.invoke(
            &mut host,
            "setProfession",
            &["Profession"],
            &[Value::Key(key("minecraft:invalid"))]
        )
        .is_err()
    );
    assert!(
        view.invoke(&mut host, "setVillagerLevel", &["int"], &[Value::Int(6)])
            .is_err()
    );
    assert!(
        view.invoke(
            &mut host,
            "setVillagerExperience",
            &["int"],
            &[Value::Int(-1)]
        )
        .is_err()
    );
    assert!(
        view.invoke(&mut host, "addTrades", &["int"], &[Value::Int(0)])
            .is_err()
    );
    assert_eq!(
        invoke(
            view,
            &mut host,
            "increaseLevel",
            &["int"],
            &[Value::Int(12)]
        ),
        Value::Bool(true)
    );
    assert_eq!(
        invoke(view, &mut host, "getVillagerLevel", &[], &[]),
        Value::Int(5)
    );
    assert_eq!(
        invoke(view, &mut host, "increaseLevel", &["int"], &[Value::Int(1)]),
        Value::Bool(false)
    );
    assert_eq!(
        host.calls
            .iter()
            .filter(|(_, call, _)| *call == NativeCall::Member("increaseMerchantCareer"))
            .count(),
        3
    );
    host.member_results
        .insert("updateTrades", Value::Bool(false));
    assert_eq!(
        invoke(view, &mut host, "addTrades", &["int"], &[Value::Int(2)]),
        Value::Bool(false)
    );
    assert_eq!(
        host.calls.last(),
        Some(&(id, NativeCall::Member("updateTrades"), vec![Value::Int(2)]))
    );
}

#[test]
fn wolf_uses_registered_variants_dye_ids_and_anger_actions() {
    let mut host = Host::default();
    let id = EntityHandle(1);
    host.add(id, EntityClass::CraftWolf);
    let pale = key("minecraft:pale");
    let classic = key("minecraft:classic");
    host.registries.extend([
        ("wolf_variant", pale.clone()),
        ("wolf_sound_variant", classic.clone()),
    ]);
    let view = CraftWolf::bind(&mut host, id).unwrap().view();
    invoke(
        view,
        &mut host,
        "setVariant",
        &["Variant"],
        &[Value::Key(pale.clone())],
    );
    invoke(
        view,
        &mut host,
        "setSoundVariant",
        &["SoundVariant"],
        &[Value::Key(classic.clone())],
    );
    assert_eq!(
        invoke(view, &mut host, "getVariant", &[], &[]),
        Value::Key(pale)
    );
    assert_eq!(
        invoke(view, &mut host, "getSoundVariant", &[], &[]),
        Value::Key(classic)
    );
    assert!(
        view.invoke(&mut host, "setVariant", &["Variant"], &[Value::Null])
            .is_err()
    );
    for color in DyeColor::ALL {
        invoke(
            view,
            &mut host,
            "setCollarColor",
            &["DyeColor"],
            &[Value::Color(color)],
        );
        assert_eq!(
            invoke(view, &mut host, "getCollarColor", &[], &[]),
            Value::Color(color)
        );
    }
    host.seed(id, &[("collarColorId", Value::Int(16))]);
    assert!(view.invoke(&mut host, "getCollarColor", &[], &[]).is_err());
    for angry in [true, false] {
        invoke(
            view,
            &mut host,
            "setAngry",
            &["boolean"],
            &[Value::Bool(angry)],
        );
        assert_eq!(
            invoke(view, &mut host, "isAngry", &[], &[]),
            Value::Bool(angry)
        );
    }
}

#[test]
fn warden_anger_caps_before_restoring_unloaded_anger_and_preserves_negative_values() {
    let mut host = Host::default();
    let (warden, target) = (EntityHandle(1), EntityHandle(2));
    host.add(warden, EntityClass::CraftWarden);
    host.add(target, EntityClass::CraftPlayer);
    let uuid = [17; 16];
    let unloaded = BTreeMap::from([(uuid, 5)]);
    host.seed(
        warden,
        &[
            (
                "angerManagement",
                Value::WardenAnger(WardenAnger {
                    unloaded,
                    ..WardenAnger::default()
                }),
            ),
            ("target", Value::Entity(target)),
        ],
    );
    host.seed(target, &[("uuid", Value::Uuid(uuid))]);
    let view = CraftWarden::bind(&mut host, warden).unwrap().view();
    let entity = Value::Entity(target);
    let set = |host: &mut Host, name, value| {
        invoke(
            view,
            host,
            name,
            &["Entity", "int"],
            &[entity.clone(), Value::Int(value)],
        )
    };
    set(&mut host, "increaseAnger", 200);
    assert_eq!(
        invoke(view, &mut host, "getAnger", &[], &[]),
        Value::Int(155)
    );
    set(&mut host, "increaseAnger", 1);
    assert_eq!(
        invoke(view, &mut host, "getHighestAnger", &[], &[]),
        Value::Int(150)
    );
    set(&mut host, "setAnger", -8);
    assert_eq!(
        invoke(
            view,
            &mut host,
            "getAnger",
            &["Entity"],
            std::slice::from_ref(&entity)
        ),
        Value::Int(-8)
    );
    assert_eq!(
        invoke(view, &mut host, "getAngerLevel", &[], &[]),
        Value::Enum("AngerLevel", "CALM".to_owned())
    );
    for (anger, expected) in [
        (39, AngerLevel::Calm),
        (40, AngerLevel::Agitated),
        (79, AngerLevel::Agitated),
        (80, AngerLevel::Angry),
    ] {
        assert_eq!(AngerLevel::for_anger(anger), expected);
    }
    invoke(view, &mut host, "clearAnger", &["Entity"], &[entity]);
    assert_eq!(
        invoke(view, &mut host, "getHighestAnger", &[], &[]),
        Value::Int(0)
    );
    assert!(matches!(
        view.invoke(
            &mut host,
            "setAnger",
            &["Entity", "int"],
            &[Value::Entity(EntityHandle(77)), Value::Int(20)]
        ),
        Err(Error::InvalidHandle(EntityHandle(77)))
    ));
}

#[test]
fn player_direct_state_and_connection_effects_use_the_same_handle() {
    let mut host = Host::default();
    let id = EntityHandle(1);
    host.add(id, EntityClass::CraftPlayer);
    host.seed(
        id,
        &[
            ("hasConnection", Value::Bool(false)),
            ("connection.protocolVersion", Value::Int(777)),
            ("abilities.flying", Value::Bool(false)),
            ("abilities.mayfly", Value::Bool(false)),
            ("experienceLevel", Value::Int(0)),
            ("totalExperience", Value::Int(99)),
            ("worldHasDefaultClock", Value::Bool(true)),
        ],
    );
    let player = CraftPlayer::bind(&mut host, id).unwrap();
    let view = player.view();
    assert_eq!(
        invoke(view, &mut host, "getProtocolVersion", &[], &[]),
        Value::Int(-1)
    );
    invoke(
        view,
        &mut host,
        "setPlayerListOrder",
        &["int"],
        &[Value::Int(3)],
    );
    assert!(host.calls.is_empty());
    assert_eq!(
        invoke(view, &mut host, "getPlayerListOrder", &[], &[]),
        Value::Int(3)
    );
    assert!(
        view.invoke(&mut host, "setFlying", &["boolean"], &[Value::Bool(true)])
            .is_err()
    );
    assert!(
        view.invoke(&mut host, "setExp", &["float"], &[Value::Float(f32::NAN)])
            .is_err()
    );
    invoke(
        view,
        &mut host,
        "setAllowFlight",
        &["boolean"],
        &[Value::Bool(true)],
    );
    invoke(
        view,
        &mut host,
        "setFlying",
        &["boolean"],
        &[Value::Bool(true)],
    );
    assert_eq!(
        invoke(view, &mut host, "isFlying", &[], &[]),
        Value::Bool(true)
    );
    invoke(
        view,
        &mut host,
        "setAllowFlight",
        &["boolean"],
        &[Value::Bool(false)],
    );
    assert_eq!(
        invoke(view, &mut host, "isFlying", &[], &[]),
        Value::Bool(false)
    );
    invoke(
        view,
        &mut host,
        "setExperienceLevelAndProgress",
        &["int"],
        &[Value::Int(1507)],
    );
    assert_eq!(
        invoke(view, &mut host, "getLevel", &[], &[]),
        Value::Int(31)
    );
    assert_eq!(
        invoke(view, &mut host, "getTotalExperience", &[], &[]),
        Value::Int(99)
    );
    assert_eq!(
        invoke(view, &mut host, "calculateTotalExperiencePoints", &[], &[]),
        Value::Int(1507)
    );
    host.seed(id, &[("hasConnection", Value::Bool(true))]);
    assert_eq!(
        invoke(view, &mut host, "getProtocolVersion", &[], &[]),
        Value::Int(777)
    );
    invoke(
        view,
        &mut host,
        "sendExperienceChange",
        &["float", "int"],
        &[Value::Float(0.5), Value::Int(2)],
    );
    assert_eq!(
        host.calls.last(),
        Some(&(
            id,
            NativeCall::Member("sendExperiencePacket"),
            vec![Value::Float(0.5), Value::Int(99), Value::Int(2)]
        ))
    );
    invoke(
        view,
        &mut host,
        "setPlayerTime",
        &["long", "boolean"],
        &[Value::Long(100), Value::Bool(false)],
    );
    assert_eq!(
        host.calls.last().unwrap().1,
        NativeCall::Member("sendClockFullSync")
    );
    assert_eq!(
        invoke(view, &mut host, "getPlayerTimeOffset", &[], &[]),
        Value::Long(100)
    );
    assert_eq!(
        invoke(view, &mut host, "isPlayerTimeRelative", &[], &[]),
        Value::Bool(false)
    );
}

#[test]
fn player_teleport_validates_and_schedules_an_owned_destination() {
    let mut host = Host::default();
    let id = EntityHandle(1);
    host.add(id, EntityClass::CraftPlayer);
    let player = CraftPlayer::bind(&mut host, id).unwrap();
    let destination = Location::at_block(key("server:world"), [9, 10, -11]);
    assert!(matches!(
        player.teleport(&mut host, &destination),
        Err(Error::Unsupported(_))
    ));
    assert!(
        player
            .teleport_async(
                &mut host,
                Location {
                    pitch: f32::INFINITY,
                    ..destination.clone()
                },
                None
            )
            .is_err()
    );
    assert!(host.queued.is_empty());
    let _completion = player
        .teleport_async(&mut host, destination.clone(), None)
        .unwrap();
    assert_eq!(
        host.queued,
        [PlayerTeleportRequest {
            player: id,
            owner: player.view().owner(),
            destination: destination.clone(),
            cause: TeleportCause::Unknown
        }]
    );
    host.subjects.get_mut(&id).unwrap().owner.generation += 1;
    assert_eq!(
        player
            .teleport_async(&mut host, destination, Some(TeleportCause::Plugin))
            .err(),
        Some(Error::StaleOwner(id))
    );
}

#[test]
fn boat_and_text_display_keep_legacy_null_and_bitfield_rules() {
    let mut host = Host::default();
    let (boat, display) = (EntityHandle(1), EntityHandle(2));
    host.add(boat, EntityClass::CraftBambooChestRaft);
    host.add(display, EntityClass::CraftTextDisplay);
    host.seed(
        boat,
        &[
            ("maxSpeed", Value::Double(0.4)),
            ("status", Value::Null),
            ("valid", Value::Bool(false)),
        ],
    );
    host.seed(display, &[("flags", Value::Byte(1 | 2 | 8))]);
    let boat = CraftBambooChestRaft::bind(&mut host, boat).unwrap().view();
    let view = CraftTextDisplay::bind(&mut host, display).unwrap().view();
    assert_eq!(
        invoke(boat, &mut host, "getWoodType", &[], &[]),
        Value::Enum("TreeSpecies", "GENERIC".to_owned())
    );
    assert_eq!(
        invoke(boat, &mut host, "getBoatType", &[], &[]),
        Value::Enum("Type", "BAMBOO".to_owned())
    );
    assert_eq!(
        invoke(boat, &mut host, "getStatus", &[], &[]),
        Value::Enum("Status", "NOT_IN_WORLD".to_owned())
    );
    invoke(
        boat,
        &mut host,
        "setMaxSpeed",
        &["double"],
        &[Value::Double(-1.0)],
    );
    assert_eq!(
        invoke(boat, &mut host, "getMaxSpeed", &[], &[]),
        Value::Double(0.4)
    );
    assert_eq!(
        invoke(view, &mut host, "getAlignment", &[], &[]),
        Value::Enum("TextAlignment", "LEFT".to_owned())
    );
    invoke(
        view,
        &mut host,
        "setAlignment",
        &["TextAlignment"],
        &[Value::Enum("TextAlignment", "RIGHT".to_owned())],
    );
    assert_eq!(
        host.calls.last(),
        Some(&(
            display,
            NativeCall::Member("setFlags"),
            vec![Value::Byte(1 | 2 | 16)]
        ))
    );
}
