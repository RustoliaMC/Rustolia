use std::any::Any;
use std::cell::Cell;

use super::*;

fn fingerprint(lines: impl IntoIterator<Item = String>) -> u64 {
    lines.into_iter().fold(0xcbf29ce484222325, |hash, line| {
        line.bytes().chain([b'\n']).fold(hash, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
    })
}

#[test]
fn source_inventory_matches_pinned_paths() {
    let entries: Vec<_> = sources().collect();
    assert_eq!(entries.len(), 224);
    assert!(entries.windows(2).all(|pair| pair[0].path < pair[1].path));
    let unmapped: Vec<_> = entries.iter().filter(|source| source.unmapped).collect();
    assert_eq!(unmapped.len(), 115);
    assert_eq!(
        fingerprint(unmapped.iter().map(|s| format!("{}\tunmapped", s.path))),
        0x33a61611e835beb8
    );
    assert_eq!(
        fingerprint(entries.iter().map(|s| {
            let state = if s.unmapped { "unmapped" } else { "partial" };
            format!("{}\t{state}", s.path)
        })),
        0x551347471aa5132e
    );
}

#[test]
fn pinned_interface_graph_and_declared_methods() {
    let interfaces: Vec<_> = Capability::ALL
        .iter()
        .copied()
        .filter(|capability| capability.java_name().starts_with("org.bukkit.entity."))
        .collect();
    assert_eq!(interfaces.len(), 219);
    let mut graph = Vec::new();
    let mut operations = Vec::new();
    let mut unsupported = Vec::new();
    for interface in interfaces {
        let java = interface.java_name();
        assert_eq!(Capability::from_java_name(java), Some(interface));
        let mut parents = vec![java];
        for parent in interface.direct_parents() {
            assert!(interface.is_a(*parent));
            assert!(!parent.is_a(interface));
            parents.push(parent.java_name());
        }
        graph.push(parents.join("|"));
        for operation in interface.declared_operations() {
            assert_eq!(operation.owner, java);
            let params = operation.parameters.join(",").replace(' ', "");
            operations.push(format!("{java}|{}|{params}", operation.name));
            if !operation.is_canvas_supported() {
                unsupported.push(*operation);
            }
        }
    }
    graph.sort_unstable();
    operations.sort_unstable();
    assert_eq!(fingerprint(graph), 0x90d3425dcb376e19);
    assert_eq!(operations.len(), 1762);
    assert_eq!(fingerprint(operations), 0xb11b66f7cfe360d7);
    assert_eq!(unsupported.len(), 6);
    assert!(
        unsupported
            .iter()
            .all(|op| { op.owner == "org.bukkit.entity.Entity" && op.name == "teleport" })
    );
    assert_eq!(
        Capability::from_java_name("org.bukkit.entity.NoSuchEntity"),
        None
    );
}

#[test]
fn multiple_inheritance_is_available_at_runtime_and_in_rust_bounds() {
    use Capability as C;
    assert!(C::Player.is_a(C::HumanEntity));
    assert!(C::Player.is_a(C::LivingEntity));
    assert!(C::Player.is_a(C::AnimalTamer));
    assert!(C::Player.is_a(C::Damageable));
    assert!(C::Player.is_a(C::CommandSender));
    assert!(!C::Player.is_a(C::Mob));
    assert!(C::EnderDragon.is_a(C::ComplexLivingEntity));
    assert!(C::EnderDragon.is_a(C::Boss));
    assert!(C::EnderDragonPart.is_a(C::Damageable));
    assert!(!C::EnderDragonPart.is_a(C::LivingEntity));
    assert!(C::TropicalFish.is_a(C::SchoolableFish));
    assert!(C::TropicalFish.is_a(C::Fish));
    assert!(C::TropicalFish.is_a(C::WaterMob));
    assert!(C::TropicalFish.is_a(C::Bucketable));
    assert!(C::HappyGhast.is_a(C::Vehicle));
    assert!(C::HappyGhast.is_a(C::Animals));
    assert!(C::ZombieNautilus.is_a(C::Tameable));
    assert!(C::ZombieNautilus.is_a(C::Vehicle));
    assert!(C::SulfurCube.is_a(C::Ageable));
    assert!(C::SulfurCube.is_a(C::PaperShearable));

    fn dragon<T: Boss + Enemy + ComplexLivingEntity>() {}
    fn ghast<T: Vehicle + Animals + Breedable>() {}
    fn fish<T: WaterMob + Bucketable + SchoolableFish>() {}
    fn cart<T: Minecart + Explosive>() {}
    dragon::<Bound<'_, dyn EnderDragon>>();
    ghast::<Bound<'_, dyn HappyGhast>>();
    fish::<Bound<'_, dyn TropicalFish>>();
    cart::<Bound<'_, dyn minecart::ExplosiveMinecart>>();
}

#[test]
fn entity_type_catalog_matches_pinned_metadata() {
    assert_eq!(EntityType::ALL.len(), 162);
    assert_eq!(
        EntityType::ALL
            .iter()
            .filter(|kind| kind.is_alive())
            .count(),
        93
    );
    let lines = EntityType::ALL.iter().map(|kind| {
        assert_eq!(EntityType::from_enum_name(kind.name()), Some(*kind));
        if let Some(key) = kind.key() {
            assert_eq!(EntityType::from_key(key), Some(*kind));
            assert_eq!(
                EntityType::from_name(&kind.legacy_name().unwrap().to_uppercase()),
                Some(*kind)
            );
        }
        if kind.legacy_id() > 0 {
            assert_eq!(
                EntityType::from_id(i32::from(kind.legacy_id())),
                Some(*kind)
            );
        }
        format!(
            "{}|{}|{}|{}|{}|{}",
            kind.name(),
            kind.key().unwrap_or_default(),
            kind.interface().map_or("", Capability::java_name),
            kind.legacy_id(),
            kind.is_spawnable(),
            kind.is_alive()
        )
    });
    assert_eq!(fingerprint(lines), 0xc4656fdebefd1346);
    assert!(!EntityType::Unknown.is_alive());
    assert!(!EntityType::Unknown.is_spawnable());
    assert!(EntityType::Player.is_alive());
    assert!(!EntityType::Player.is_spawnable());
    assert!(!EntityType::FishingBobber.is_spawnable());
    assert!(EntityType::CopperGolem.is_alive());
    assert_eq!(EntityType::from_id(32_768), None);
    assert_eq!(EntityType::from_id(-1), None);
    assert_eq!(EntityType::from_id(-65_482), Some(EntityType::Zombie));
    assert_eq!(EntityType::from_key("minecraft:unknown"), None);
}

#[test]
fn pose_spawn_and_nested_values_match_paper() {
    const POSES: &str = "STANDING FALL_FLYING SLEEPING SWIMMING SPIN_ATTACK SNEAKING LONG_JUMPING DYING CROAKING USING_TONGUE SITTING ROARING SNIFFING EMERGING DIGGING SLIDING SHOOTING INHALING";
    const CATEGORIES: &str =
        "MONSTER ANIMAL WATER_ANIMAL WATER_AMBIENT WATER_UNDERGROUND_CREATURE AMBIENT AXOLOTL MISC";
    assert!(
        Pose::ALL
            .iter()
            .map(|pose| pose.name())
            .eq(POSES.split_whitespace())
    );
    assert!(
        SpawnCategory::ALL
            .iter()
            .map(|category| category.name())
            .eq(CATEGORIES.split_whitespace())
    );
    assert_eq!(Pose::from_ordinal(5), Some(Pose::Sneaking));
    assert_eq!(Pose::from_ordinal(18), None);
    assert_eq!(Pose::from_name("CROUCHING"), None);
    assert_eq!(SpawnCategory::from_ordinal(8), None);
    assert!(PandaGene::Brown.is_recessive());
    assert!(!PandaGene::Playful.is_recessive());
    assert_eq!(HorseColor::ALL.len(), 7);
    assert_eq!(HorseStyle::ALL.len(), 5);
    assert_eq!(TropicalFishPattern::ALL.len(), 12);
    assert_eq!(
        TextDisplayTextAlignment::from_name("CENTER"),
        Some(TextDisplayTextAlignment::Center)
    );
    assert_eq!(OcelotType::from_id(-1), None);
    assert_eq!(
        BoatType::DarkOak.material_key(),
        "minecraft:dark_oak_planks"
    );
    assert_eq!(
        DisplayBrightness::new(2, 15).map(DisplayBrightness::sky_light),
        Some(15)
    );
    assert_eq!(DisplayBrightness::new(16, 0), None);
    assert_eq!(CopperGolemOxidizing::at_time(-1), None);
    assert!(
        matches!(CopperGolemOxidizing::at_time(32), Some(CopperGolemOxidizing::AtTime(time)) if time.time() == 32)
    );
}

#[test]
fn registry_values_preserve_builtin_and_custom_keys() {
    assert_eq!(VillagerProfession::BUILT_INS.len(), 15);
    assert_eq!(VillagerType::BUILT_INS.len(), 7);
    assert_eq!(CatType::BUILT_INS.len(), 11);
    assert_eq!(FrogVariant::BUILT_INS.len(), 3);
    assert_eq!(WolfVariant::BUILT_INS.len(), 9);
    assert_eq!(
        VillagerProfession::CARTOGRAPHER.translation_key(),
        "entity.minecraft.villager.cartographer"
    );
    assert_eq!(WolfSoundVariant::PUGLIN.key().as_str(), "minecraft:puglin");
    let key: NamespacedKey = "custom:mountain/wolf".parse().unwrap();
    assert_eq!(WolfVariant::from_key(key.clone()).key(), &key);
    assert_eq!(
        NamespacedKey::parse(":snow").unwrap().as_str(),
        "minecraft:snow"
    );
    assert_eq!(NamespacedKey::parse("minecraft:Invalid"), None);
    assert_eq!(NamespacedKey::parse("foo:bar:baz"), None);
}

#[test]
fn all_boat_files_and_chest_inheritance_match_paper() {
    use Capability as C;
    let sources: Vec<_> = sources()
        .filter(|source| source.path.starts_with("boat/"))
        .collect();
    assert_eq!(sources.len(), 23);
    assert!(sources.iter().all(|source| source.unmapped));
    let classes: Vec<_> = Capability::ALL
        .iter()
        .copied()
        .filter(|class| class.java_name().starts_with("org.bukkit.entity.boat."))
        .collect();
    assert_eq!(classes.len(), 22);
    let mut chest_count = 0;
    for class in classes {
        let name = class
            .java_name()
            .strip_prefix("org.bukkit.entity.boat.")
            .unwrap();
        assert!(
            sources
                .iter()
                .any(|source| source.path == format!("boat/{name}.java"))
        );
        assert!(class.is_a(C::Vehicle));
        assert!(class.is_a(C::Boat));
        assert!(class.is_a(C::Leashable));
        let has_chest = name.contains("Chest");
        assert_eq!(
            class.direct_parents(),
            if has_chest {
                &[C::ChestBoat]
            } else {
                &[C::Boat]
            }
        );
        assert_eq!(class.is_a(C::InventoryHolder), has_chest);
        assert_eq!(
            EntityType::ALL
                .iter()
                .filter(|kind| kind.interface() == Some(class))
                .count(),
            1
        );
        chest_count += usize::from(has_chest);
    }
    assert_eq!(chest_count, 11);
    assert!(EntityType::BambooChestRaft.supports(C::ChestBoat));
    assert!(!EntityType::BambooRaft.supports(C::ChestBoat));
}

#[test]
fn all_memory_keys_match_paper_value_types() {
    assert_eq!(MemoryKind::ALL.len(), 45);
    let lines = MemoryKind::ALL.iter().map(|kind| {
        assert_eq!(MemoryKind::from_key(kind.key()), Some(*kind));
        format!("{}|{:?}", kind.key(), kind.memory_type())
    });
    assert_eq!(fingerprint(lines), 0x31d9757ace111822);
    assert_eq!(MemoryKey::from_key("minecraft:home"), Some(memory::HOME));
    assert_eq!(MemoryKey::<bool>::from_key("minecraft:home"), None);
    assert_eq!(
        memory::LIKED_NOTEBLOCK_POSITION.key(),
        "minecraft:liked_noteblock"
    );
    assert_eq!(
        memory::SNIFFER_EXPLORED_POSITIONS.memory_type(),
        MemoryType::Location
    );
    assert_eq!(MemoryKind::from_key("other:home"), None);
    assert_eq!(MemoryKind::from_key("minecraft:none"), None);
}

const HANDLE: EntityHandle = EntityHandle::new(12, 3);
struct Host<'a> {
    kind: &'a Cell<Option<ObjectKind>>,
    damage: f64,
    anger: Option<Uuid>,
    bad_reply: bool,
}

impl EntityBackend for Host<'_> {
    fn kind(&self, handle: EntityHandle) -> Result<ObjectKind> {
        if handle != HANDLE {
            return Err(EntityError::Missing(handle));
        }
        self.kind.get().ok_or(EntityError::Missing(handle))
    }

    fn invoke(
        &mut self,
        receiver: Option<EntityHandle>,
        operation: Operation,
        arguments: &[&dyn Any],
    ) -> Result<Box<dyn Any>> {
        match (
            receiver,
            operation.owner,
            operation.name,
            operation.parameters,
            arguments,
        ) {
            (Some(HANDLE), "org.bukkit.entity.Damageable", "damage", ["double"], [amount]) => {
                self.damage += *amount.downcast_ref::<f64>().unwrap();
                Ok(Box::new(()))
            }
            (
                Some(HANDLE),
                "org.bukkit.entity.LivingEntity",
                "setMemory",
                ["MemoryKey<T>", "T"],
                [key, value],
            ) => {
                assert_eq!(
                    key.downcast_ref::<MemoryKey<Uuid>>(),
                    Some(&memory::ANGRY_AT)
                );
                self.anger = *value.downcast_ref::<Option<Uuid>>().unwrap();
                Ok(Box::new(()))
            }
            (
                Some(HANDLE),
                "org.bukkit.entity.LivingEntity",
                "getMemory",
                ["MemoryKey<T>"],
                [_],
            ) => Ok(Box::new(self.anger)),
            (Some(HANDLE), "org.bukkit.entity.Entity", "getPose", [], []) if self.bad_reply => {
                Ok(Box::new(false))
            }
            (Some(HANDLE), "org.bukkit.entity.Entity", "getPose", [], []) => {
                Ok(Box::new(Pose::Standing))
            }
            (Some(HANDLE), "org.bukkit.entity.Entity", "getOrigin", [], []) => {
                Ok(Box::new(None::<Location>))
            }
            (None, "org.bukkit.entity.EntityType", "getSpawnCategory", [], [kind]) => {
                assert_eq!(kind.downcast_ref::<EntityType>(), Some(&EntityType::Zombie));
                Ok(Box::new(SpawnCategory::Monster))
            }
            _ => Err(EntityError::UnsupportedOperation(operation)),
        }
    }
}

#[test]
fn checked_handles_dispatch_inherited_operations_and_typed_memory() {
    let kind = Cell::new(Some(ObjectKind::Entity(EntityType::Zombie)));
    let mut host = Host {
        kind: &kind,
        damage: 0.0,
        anger: None,
        bad_reply: false,
    };
    let zombie = ObjectRef::<dyn Zombie>::checked(&host, HANDLE).unwrap();
    let object = zombie.upcast::<dyn Entity>();
    assert_eq!(
        object.cast::<dyn LivingEntity>(&host).unwrap(),
        zombie.upcast()
    );
    assert!(matches!(
        object.cast::<dyn Boat>(&host),
        Err(EntityError::UnsupportedCapability { .. })
    ));
    let mut bound = zombie.bind(&mut host).unwrap();
    bound.damage(2.0).unwrap();
    bound.set_memory(memory::ANGRY_AT, Some(Uuid(42))).unwrap();
    assert_eq!(bound.get_memory(memory::ANGRY_AT).unwrap(), Some(Uuid(42)));
    bound.set_memory(memory::ANGRY_AT, None).unwrap();
    assert_eq!(bound.get_memory(memory::ANGRY_AT).unwrap(), None);
    let entity: &mut dyn Entity = &mut bound;
    assert_eq!(entity.get_pose(), Ok(Pose::Standing));
    assert_eq!(host.damage, 2.0);
    assert_eq!(
        EntityType::Zombie.spawn_category(&mut host),
        Ok(Some(SpawnCategory::Monster))
    );
    assert_eq!(EntityType::Unknown.spawn_category(&mut host), Ok(None));
}

#[test]
fn stale_handles_and_backend_type_errors_are_reported() {
    let kind = Cell::new(Some(ObjectKind::Entity(EntityType::Zombie)));
    let mut host = Host {
        kind: &kind,
        damage: 0.0,
        anger: None,
        bad_reply: true,
    };
    let entity = ObjectRef::<dyn Zombie>::checked(&host, HANDLE).unwrap();
    let mut bound = entity.bind(&mut host).unwrap();
    assert!(matches!(
        bound.get_pose(),
        Err(EntityError::InvalidReply { .. })
    ));
    kind.set(Some(ObjectKind::Entity(EntityType::Player)));
    assert!(matches!(
        bound.get_pose(),
        Err(EntityError::UnsupportedCapability { .. })
    ));
    kind.set(None);
    assert_eq!(bound.get_pose(), Err(EntityError::Missing(HANDLE)));
    assert!(matches!(
        entity.bind(&mut host),
        Err(EntityError::Missing(HANDLE))
    ));
}

#[test]
fn java_defaults_can_delegate_to_inherited_operations() {
    let kind = Cell::new(Some(ObjectKind::Entity(EntityType::Zombie)));
    let mut host = Host {
        kind: &kind,
        damage: 0.0,
        anger: None,
        bad_reply: false,
    };
    let zombie = ObjectRef::<dyn Zombie>::checked(&host, HANDLE).unwrap();
    assert_eq!(
        zombie.bind(&mut host).unwrap().supports_breaking_doors(),
        Ok(true)
    );

    kind.set(Some(ObjectKind::Entity(EntityType::Tnt)));
    let tnt = ObjectRef::<dyn TNTPrimed>::checked(&host, HANDLE).unwrap();
    assert_eq!(tnt.bind(&mut host).unwrap().get_source_loc(), Ok(None));
}
