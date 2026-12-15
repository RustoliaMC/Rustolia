use std::{collections::BTreeMap, net::Ipv4Addr, time::Duration};

use super::{
    Uuid,
    block::{
        BlockEntityData, BlockError, BlockWorld, Compound, CraftBlock, CraftBlockData,
        CraftBlockStates, LiveBlockEntity, Tag, TileSnapshot, UpdateFlags,
    },
    container::{Chest, CraftChest, CraftFurnaceFurnace, Furnace},
    loot::{
        NBT_ROOT, PaperLootable, PaperLootableInventoryData, RefillConfig, RefillError,
        SavedLootableData,
    },
    network::{
        PaperLegacyStatusClient, PaperNetworkClient, PaperStatusClient, PingInput, ServerStatus,
        StandardPaperServerListPingEventImpl, StatusPlayerList,
    },
    profile::{
        CraftPlayerProfile, GameProfile, NameAndId, ProfileCache, ProfileProperty, ProfileResult,
        ProfileServices, ResolvableProfile, SharedPlayerProfile,
    },
    sign::{CraftHangingSign, CraftSign, CraftSignSide, HangingSign, InvalidLine, Side, Sign},
    spawner::{CraftTrialSpawner, CraftVault, TrialSpawner, Vault},
    tiles::DyeColor,
    version::{
        BuildInfo, FetchError, PaperVersionFetcher, UpdateDistance, VERSION_CACHE_TIME,
        VersionHistoryManager, VersionTransport,
    },
};

const ALICE: Uuid = [1; 16];
const BOB: Uuid = [2; 16];
const AT: CraftBlock = CraftBlock {
    world: 23,
    position: [-1, 70, 24],
};

#[derive(Default)]
struct TestWorld {
    block: Option<CraftBlockData>,
    tile: Option<LiveBlockEntity>,
    writes: Vec<UpdateFlags>,
    changes: usize,
    generation: u64,
    live: bool,
}

impl TestWorld {
    fn put(&mut self, material: &str) {
        self.set_block(AT, CraftBlockData::new(material), UpdateFlags::ALL);
        self.writes.clear();
    }

    fn tile(&self) -> &TileSnapshot {
        &self.tile.as_ref().unwrap().snapshot
    }
}

impl BlockWorld for TestWorld {
    fn block(&self, at: CraftBlock) -> Option<&CraftBlockData> {
        (AT == at).then_some(self.block.as_ref()).flatten()
    }

    fn set_block(&mut self, at: CraftBlock, block: CraftBlockData, flags: UpdateFlags) -> bool {
        if AT != at {
            return false;
        }
        self.writes.push(flags);
        if self.block.as_ref() == Some(&block) {
            return false;
        }
        if self
            .block
            .as_ref()
            .is_none_or(|old| old.material != block.material)
        {
            self.generation += 1;
            let snapshot = match block.material.as_str() {
                "minecraft:chest" => Some(TileSnapshot::new(Chest::default())),
                "minecraft:furnace" => Some(TileSnapshot::new(Furnace::default())),
                "minecraft:oak_sign" => Some(TileSnapshot::new(Sign::default())),
                "minecraft:oak_hanging_sign" => Some(TileSnapshot::new(HangingSign::default())),
                "minecraft:trial_spawner" => Some(TileSnapshot::new(TrialSpawner::default())),
                "minecraft:vault" => Some(TileSnapshot::new(Vault::default())),
                _ => None,
            };
            self.tile = snapshot.map(|snapshot| LiveBlockEntity {
                snapshot,
                generation: self.generation,
            });
        }
        self.block = Some(block);
        true
    }

    fn block_entity(&self, at: CraftBlock) -> Option<&LiveBlockEntity> {
        (AT == at).then_some(self.tile.as_ref()).flatten()
    }

    fn block_entity_mut(&mut self, at: CraftBlock) -> Option<&mut LiveBlockEntity> {
        (AT == at).then_some(self.tile.as_mut()).flatten()
    }

    fn block_entity_changed(&mut self, at: CraftBlock) {
        assert_eq!(at, AT);
        self.changes += 1;
    }

    fn is_world_generation(&self, _: CraftBlock) -> bool {
        false
    }

    fn tile_entity_snapshot_creation(&self) -> bool {
        !self.live
    }
}

#[test]
fn detached_block_update_is_successful_and_copies_preserve_location_rules() {
    let mut world = TestWorld::default();
    world.put("minecraft:stone");
    let mut detached = AT.capture(&world).unwrap().copy_at(None);
    detached.block = CraftBlockData::new("minecraft:dirt");
    assert_eq!(AT.chunk(), [-1, 1]);
    assert_eq!(detached.position(), AT.position);
    assert!(!detached.is_placed());
    assert!(detached.update(&mut world, true, true));
    assert!(!detached.place(&mut world, UpdateFlags::ALL));
    assert!(world.writes.is_empty());
    let placed = detached.copy_at(Some(AT));
    assert!(!placed.update(&mut world, false, true));
    assert!(placed.update(&mut world, true, true));
    assert_eq!(world.block(AT).unwrap().material, "minecraft:dirt");
    assert_eq!(world.writes, [UpdateFlags::ALL]);
}

#[test]
fn placed_snapshot_commits_on_force_and_preserves_native_tile_identity() {
    let mut world = TestWorld::default();
    world.put("minecraft:chest");
    let mut chest: CraftChest = CraftBlockStates::capture(&world, AT)
        .unwrap()
        .typed(&world)
        .unwrap();
    chest
        .edit(&mut world, |chest| {
            chest.lootable.container.custom_name = Some("Stored".into())
        })
        .unwrap();
    chest
        .entity_state_mut()
        .edit_persistent_data(&mut world, |data| {
            data.insert("plugin:key".into(), Tag::Int(4))
        })
        .unwrap();
    assert!(world.tile().persistent_data.is_empty());
    world.put("minecraft:furnace");
    assert!(!chest.update(&mut world, false, false));
    assert_eq!(world.changes, 0);
    assert!(world.writes.is_empty());
    assert!(chest.update(&mut world, true, false));
    assert!(
        matches!(&world.tile().data, BlockEntityData::Chest(chest) if chest.lootable.container.custom_name.as_deref() == Some("Stored"))
    );
    assert_eq!(world.tile().persistent_data["plugin:key"], Tag::Int(4));
    assert_eq!(world.writes[0].0, 2 | 16 | 512);
    let generation = world.tile.as_ref().unwrap().generation;
    assert!(chest.update(&mut world, false, true));
    assert_eq!(world.tile.as_ref().unwrap().generation, generation);
    assert_eq!(world.changes, 2);
}

#[test]
fn incompatible_entity_after_force_receives_no_snapshot_data() {
    let mut world = TestWorld::default();
    world.put("minecraft:chest");
    let mut chest: CraftChest = CraftBlockStates::capture(&world, AT)
        .unwrap()
        .typed(&world)
        .unwrap();
    chest.state_mut().block = CraftBlockData::new("minecraft:furnace");
    assert!(chest.update(&mut world, true, true));
    assert!(matches!(world.tile().data, BlockEntityData::Furnace(_)));
    assert_eq!(world.changes, 0);
    let furnace: CraftFurnaceFurnace = CraftBlockStates::capture(&world, AT)
        .unwrap()
        .typed(&world)
        .unwrap();
    assert_eq!(furnace.data(&world).unwrap().timing.burn_time, 0);
}

#[test]
fn canvas_live_mode_edits_the_world_and_rejects_replaced_handles() {
    let mut world = TestWorld {
        live: true,
        ..Default::default()
    };
    world.put("minecraft:chest");
    let mut chest: CraftChest = CraftBlockStates::capture(&world, AT)
        .unwrap()
        .typed(&world)
        .unwrap();
    assert!(!chest.entity_state().is_snapshot());
    chest
        .edit(&mut world, |live| {
            live.lootable.container.set_legacy_lock(Some("key".into()))
        })
        .unwrap();
    assert!(
        matches!(&world.tile().data, BlockEntityData::Chest(chest) if chest.lootable.container.legacy_lock() == Some("key"))
    );
    let mut detached = chest.copy_at(&world, None).unwrap();
    assert!(detached.entity_state().is_snapshot());
    detached
        .edit(&mut world, |data| {
            data.lootable.container.set_legacy_lock(None)
        })
        .unwrap();
    assert!(chest.data(&world).unwrap().lootable.container.is_locked());
    world.put("minecraft:stone");
    world.put("minecraft:chest");
    assert!(matches!(chest.data(&world), Err(BlockError::WrongEntity)));
    assert!(matches!(
        chest.edit(&mut world, |_| ()),
        Err(BlockError::WrongEntity)
    ));
    assert!(chest.update(&mut world, false, true));
    assert_eq!(world.changes, 0);
    assert!(detached.update(&mut world, false, true));
}

#[test]
fn sign_lines_are_bounded_and_front_and_back_commit_independently() {
    let mut world = TestWorld::default();
    world.put("minecraft:oak_sign");
    let mut sign: CraftSign = CraftBlockStates::capture(&world, AT)
        .unwrap()
        .typed(&world)
        .unwrap();
    sign.edit(&mut world, |data| {
        data.side_mut(Side::Front).set_line(3, "front").unwrap();
        data.side_mut(Side::Back).set_line(3, "back").unwrap();
        assert_eq!(data.side(Side::Back).line(4), Err(InvalidLine(4)));
        assert_eq!(
            data.side_mut(Side::Front).set_line(usize::MAX, "ignored"),
            Err(InvalidLine(usize::MAX))
        );
        data.side_mut(Side::Back).glowing = true;
        data.waxed = true;
    })
    .unwrap();
    assert!(
        matches!(&world.tile().data, BlockEntityData::Sign(sign) if sign.side(Side::Front).line(3) == Ok(""))
    );
    assert!(sign.update(&mut world, false, true));
    assert!(matches!(&world.tile().data, BlockEntityData::Sign(sign)
        if sign.side(Side::Front).line(3) == Ok("front") && sign.side(Side::Back).line(3) == Ok("back")
        && sign.side(Side::Back).glowing && sign.waxed));
    world.put("minecraft:oak_hanging_sign");
    let mut hanging: CraftHangingSign = CraftBlockStates::capture(&world, AT)
        .unwrap()
        .typed(&world)
        .unwrap();
    hanging
        .edit(&mut world, |data| {
            data.0.side_mut(Side::Back).set_line(0, "hanging")
        })
        .unwrap()
        .unwrap();
    assert!(hanging.update(&mut world, false, true));
    assert!(
        matches!(&world.tile().data, BlockEntityData::HangingSign(sign) if sign.0.side(Side::Back).line(0) == Ok("hanging"))
    );
}

#[test]
fn sign_preserves_filtered_content_when_line_is_unchanged() {
    let mut side = CraftSignSide::from_lines(
        CraftSignSide::sanitize_lines([Some("visible"), None]),
        CraftSignSide::sanitize_lines([Some("filtered")]),
        DyeColor::Black,
        false,
    );
    side.set_line(0, "visible").unwrap();
    assert_eq!(side.filtered_lines()[0], "filtered");
    side.set_line(0, "edited").unwrap();
    assert_eq!(side.filtered_lines()[0], "edited");
    side.set_line(0, "visible").unwrap();
    assert_eq!(side.filtered_lines()[0], "filtered");
}

#[test]
fn trial_spawner_and_vault_edits_commit_via_the_same_handle_api() {
    let mut world = TestWorld::default();
    world.put("minecraft:trial_spawner");
    world
        .block
        .as_mut()
        .unwrap()
        .properties
        .insert("ominous".into(), "false".into());
    let mut spawner: CraftTrialSpawner = CraftBlockStates::capture(&world, AT)
        .unwrap()
        .typed(&world)
        .unwrap();
    spawner
        .edit(&mut world, |data| {
            data.tracked_players.insert(ALICE);
            data.ominous.delay = 50;
        })
        .unwrap();
    spawner.set_ominous(&mut world, true).unwrap();
    assert!(!world.block(AT).unwrap().properties["ominous"].eq("true"));
    assert!(spawner.update(&mut world, false, true));
    assert!(
        matches!(&world.tile().data, BlockEntityData::TrialSpawner(data) if data.ominous.delay == 50 && data.tracked_players.contains(&ALICE))
    );

    world.put("minecraft:vault");
    let mut vault: CraftVault = CraftBlockStates::capture(&world, AT)
        .unwrap()
        .typed(&world)
        .unwrap();
    vault
        .edit(&mut world, |data| {
            assert!(!data.set_activation_range(f64::INFINITY));
            assert!(!data.set_activation_range(5.0));
            assert!(data.set_deactivation_range(8.0));
            assert!(data.set_activation_range(5.0));
            assert!(data.add_rewarded_player(ALICE));
            assert!(!data.add_rewarded_player(ALICE));
        })
        .unwrap();
    assert!(vault.update(&mut world, false, true));
    assert!(matches!(&world.tile().data, BlockEntityData::Vault(data)
        if data.activation_range() == 5.0 && data.rewarded_players().eq([ALICE])));
}

fn loot_setup() -> (PaperLootable, RefillConfig, PaperLootableInventoryData) {
    (
        PaperLootable {
            table: Some("minecraft:chests/example".into()),
            seed: 27,
        },
        RefillConfig {
            auto_replenish: true,
            refresh_min_seconds: 1,
            refresh_max_seconds: 4,
            restrict_player_reloot_seconds: Some(2),
            ..RefillConfig::default()
        },
        PaperLootableInventoryData::default(),
    )
}

#[test]
fn refill_first_fill_counts_and_delay_uses_both_inclusive_endpoints() {
    let (mut table, mut config, mut loot) = loot_setup();
    assert!(!loot.should_replenish(
        &PaperLootable::default(),
        &config,
        AT,
        Some(ALICE),
        10,
        |_| unreachable!()
    ));
    assert!(loot.should_replenish(&table, &config, AT, None, 10, |_| unreachable!()));
    assert!(
        !loot
            .should_clear_loot_table(&mut table, &config, None, 10, |range| {
                assert_eq!(range, 1..=4);
                *range.end()
            })
            .unwrap()
    );
    assert_eq!(loot.next_refill(), 4010);
    assert_eq!(loot.last_fill(), 10);
    assert_eq!(loot.num_refills(), 1);
    assert_eq!(table.seed, 0);
    assert!(loot.has_pending_refill());
    assert!(!loot.has_player_looted(ALICE));
    assert!(!loot.should_replenish(&table, &config, AT, None, 4010, |_| unreachable!()));
    assert!(!loot.should_replenish(&table, &config, AT, Some(ALICE), 4009, |_| unreachable!()));
    assert!(
        loot.should_replenish(&table, &config, AT, Some(ALICE), 4010, |event| {
            assert_eq!(event.inventory, AT);
            assert_eq!(event.player, ALICE);
            assert!(!event.cancelled);
        })
    );
    assert!(
        !loot
            .should_clear_loot_table(&mut table, &config, Some(ALICE), 4010, |range| *range
                .start())
            .unwrap()
    );
    assert_eq!(loot.next_refill(), 5010);
    assert_eq!(loot.num_refills(), 2);
    config.max_refills = Some(2);
    assert!(!loot.should_replenish(&table, &config, AT, Some(BOB), 5010, |_| unreachable!()));
}

#[test]
fn refill_reloot_boundary_and_event_can_cancel_or_uncancel() {
    let (mut table, mut config, mut loot) = loot_setup();
    loot.should_clear_loot_table(&mut table, &config, Some(ALICE), 1000, |range| {
        *range.start()
    })
    .unwrap();
    assert_eq!(loot.last_looted(ALICE), Some(1000));
    assert!(!loot.can_player_loot(ALICE, &config, 3000));
    assert!(loot.can_player_loot(ALICE, &config, 3001));
    assert!(!loot.should_replenish(&table, &config, AT, Some(ALICE), 3000, |_| {}));
    assert!(
        loot.should_replenish(&table, &config, AT, Some(ALICE), 3000, |event| {
            assert!(event.cancelled);
            event.cancelled = false;
        })
    );
    assert!(
        !loot.should_replenish(&table, &config, AT, Some(BOB), 3000, |event| event
            .cancelled =
            true)
    );
    assert!(loot.set_has_player_looted(ALICE, true, 2999));
    assert_eq!(loot.last_looted(ALICE), Some(1000));
    config.restrict_player_reloot_seconds = None;
    assert!(!loot.can_player_loot(ALICE, &config, i64::MAX));
    assert!(loot.set_has_player_looted(ALICE, false, 3000));
    assert!(loot.can_player_loot(ALICE, &config, 3000));
}

#[test]
fn refill_invalid_interval_is_atomic_and_large_timestamps_are_bounded() {
    let (mut table, mut config, mut loot) = loot_setup();
    config.refresh_min_seconds = u64::MAX;
    assert_eq!(
        loot.should_clear_loot_table(&mut table, &config, Some(ALICE), 19, |_| unreachable!()),
        Err(RefillError::InvertedInterval)
    );
    assert_eq!(loot, PaperLootableInventoryData::default());
    assert_eq!(table.seed, 27);
    config.refresh_max_seconds = u64::MAX;
    loot.should_clear_loot_table(&mut table, &config, Some(ALICE), i64::MAX - 5, |range| {
        *range.end()
    })
    .unwrap();
    assert_eq!(loot.next_refill(), i64::MAX);
    assert_eq!(loot.set_next_refill(-5), i64::MAX);
    assert!(!loot.has_pending_refill());
    config.auto_replenish = false;
    assert!(loot.should_replenish(&table, &config, AT, None, 0, |_| unreachable!()));
    assert!(
        loot.should_clear_loot_table(&mut table, &config, None, 8, |_| unreachable!())
            .unwrap()
    );
    assert_eq!(loot.num_refills(), 1);
}

#[test]
fn loot_persistence_uses_paper_keys_and_load_defaults() {
    let (mut table, config, mut loot) = loot_setup();
    let mut root = Compound::new();
    assert_eq!(loot.save_nbt(), None);
    loot.should_clear_loot_table(&mut table, &config, Some(ALICE), 0, |range| *range.start())
        .unwrap();
    loot.save_nbt().unwrap().write(&mut root);
    assert!(
        matches!(&root[NBT_ROOT], Tag::Compound(data) if data.get("nextRefill") == Some(&Tag::Long(1000)))
    );
    assert_eq!(
        PaperLootableInventoryData::load_nbt(SavedLootableData::read(&root)),
        loot
    );
    SavedLootableData::default().write(&mut root);
    assert!(!root.contains_key(NBT_ROOT));
    assert_eq!(
        PaperLootableInventoryData::load_nbt(SavedLootableData::read(&root)),
        PaperLootableInventoryData::default()
    );
}

#[derive(Default)]
struct TestProfiles {
    filled: Option<GameProfile>,
    requested: Vec<(Uuid, bool)>,
    fetched: Option<ProfileResult>,
}

impl ProfileCache for TestProfiles {
    fn filled_by_name(&mut self, name: &str) -> Option<GameProfile> {
        self.filled
            .as_ref()
            .filter(|profile| profile.name == name)
            .cloned()
    }
    fn filled_by_id(&mut self, id: Uuid) -> Option<GameProfile> {
        self.filled
            .as_ref()
            .filter(|profile| profile.id == id)
            .cloned()
    }
    fn identity_by_name(&mut self, _: &str) -> Option<GameProfile> {
        None
    }
    fn identity_by_id(&mut self, _: Uuid) -> Option<GameProfile> {
        None
    }
    fn store_filled(&mut self, profile: GameProfile) {
        self.filled = Some(profile);
    }
}

impl ProfileServices for TestProfiles {
    fn raw_fetch(&mut self, id: Uuid, secure: bool) -> Option<ProfileResult> {
        self.requested.push((id, secure));
        self.fetched.clone()
    }
}

fn textures(value: &str) -> ProfileProperty {
    ProfileProperty {
        name: "textures".into(),
        value: value.into(),
        signature: None,
    }
}

#[test]
fn profile_completeness_requires_id_and_nonblank_name_but_no_textures() {
    let mut profile = CraftPlayerProfile::new(Some(ALICE), None).unwrap();
    assert_eq!(
        profile.build_resolvable_profile(),
        ResolvableProfile::Id(ALICE)
    );
    assert!(!profile.is_complete());
    profile.set_name(Some("".into())).unwrap();
    assert!(!profile.is_complete());
    assert!(
        !CraftPlayerProfile::from_game_profile(GameProfile {
            id: ALICE,
            name: " \t".into(),
            properties: vec![]
        })
        .is_complete()
    );
    profile.set_name(Some("Alice".into())).unwrap();
    assert!(profile.is_complete());
    assert!(!profile.has_textures());
    assert!(CraftPlayerProfile::new(Some(ALICE), Some("12345678901234567".into())).is_err());
    profile.set_id(None);
    assert!(!profile.is_complete());
    assert_eq!(
        profile.build_resolvable_profile(),
        ResolvableProfile::Name("Alice".into())
    );
}

#[test]
fn profile_online_fetch_is_secure_and_offline_can_complete_without_textures() {
    let mut profile = CraftPlayerProfile::new(Some(ALICE), Some("Alice".into())).unwrap();
    let mut services = TestProfiles {
        fetched: Some(ProfileResult {
            profile: GameProfile {
                id: ALICE,
                name: "Alice".into(),
                properties: vec![textures("signed")],
            },
            actions: Default::default(),
        }),
        ..Default::default()
    };
    assert!(profile.complete(&mut services, false, true));
    assert!(services.requested.is_empty());
    assert!(profile.complete(&mut services, true, true));
    assert_eq!(services.requested, [(ALICE, true)]);
    assert_eq!(profile.property("textures").unwrap().value, "signed");
    assert_eq!(
        services.filled.as_ref().unwrap().properties,
        [textures("signed")]
    );
    let mut offline = CraftPlayerProfile::new(None, Some("Alice".into())).unwrap();
    assert!(offline.complete(&mut services, true, false));
    assert_eq!(offline.id(), Some(super::profile::offline_uuid("Alice")));
    assert!(!offline.has_textures());
    assert_eq!(services.requested.len(), 1);
}

fn ping_input() -> PingInput {
    PingInput {
        motd: "one\ntwo".into(),
        brand: "Canvas".into(),
        server_version: "26.3".into(),
        player_count: 1,
        max_players: 8,
        online_players: vec![NameAndId {
            id: ALICE,
            name: "Alice".into(),
        }],
        icon: Some(vec![1]),
        enforce_secure_profile: true,
    }
}

fn status_client() -> PaperNetworkClient {
    PaperNetworkClient {
        socket_address: None,
        protocol_version: 123,
        virtual_host: Some(PaperNetworkClient::prepare_virtual_host(
            "play.example.\0FML\0",
            25565,
        )),
    }
}

#[test]
fn standard_ping_supports_hiding_cancelling_and_the_pre_tick_missing_status() {
    let client = status_client();
    assert_eq!(client.virtual_host.as_ref().unwrap().host, "play.example");
    assert_eq!(client.address(), (Ipv4Addr::LOCALHOST, 0).into());
    let result = StandardPaperServerListPingEventImpl::process_request(
        ping_input(),
        PaperStatusClient(client.clone()),
        None,
        |event| {
            assert_eq!(event.protocol_version, -1);
            assert!(event.listed_players().is_empty());
            event.hide_players = true;
            assert_eq!(event.num_players(), -1);
        },
    )
    .unwrap();
    assert_eq!(result.players, None);
    assert_eq!(result.icon, Some(vec![1]));
    assert!(result.enforce_secure_profile);
    assert!(
        StandardPaperServerListPingEventImpl::process_request(
            ping_input(),
            PaperStatusClient(client),
            None,
            |event| event.cancelled = true
        )
        .is_none()
    );
}

#[test]
fn standard_ping_removes_player_from_sample_without_changing_custom_count() {
    let input = ping_input();
    let cached = ServerStatus {
        motd: "cached".into(),
        version: "Paper".into(),
        protocol_version: 50,
        icon: None,
        players: Some(StatusPlayerList {
            max: 50,
            online: 1,
            sample: input.online_players.clone(),
        }),
        enforce_secure_profile: false,
    };
    let result = StandardPaperServerListPingEventImpl::process_request(
        input,
        PaperStatusClient(status_client()),
        Some(cached),
        |event| {
            assert_eq!(event.player_sample().next().unwrap().id(), Some(ALICE));
            assert_eq!(event.num_players(), 1);
            event.set_num_players(10);
            assert!(event.remove_online_player(ALICE));
            assert!(!event.remove_online_player(ALICE));
        },
    )
    .unwrap();
    let players = result.players.unwrap();
    assert_eq!(players.online, 10);
    assert_eq!(players.max, 8);
    assert!(players.sample.is_empty());
    assert_eq!(result.protocol_version, 50);
}

#[test]
fn legacy_ping_uses_byte_max_version_and_first_line() {
    let event = PaperLegacyStatusClient(status_client())
        .process_request(ping_input(), |_| {})
        .unwrap();
    assert!(event.client.is_legacy());
    assert_eq!(event.protocol_version, 127);
    assert!(event.icon.is_none());
    assert_eq!(PaperLegacyStatusClient::motd(&event.motd), "one");
    assert_eq!(
        PaperLegacyStatusClient::unformatted_motd("one§\ntwo"),
        "one"
    );
}

#[test]
fn version_history_rotates_once_and_round_trips_paper_json() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("version_history.json");
    let initial = VersionHistoryManager::load_and_record(&path, "first").unwrap();
    assert_eq!(initial.data.old_version, None);
    let next = VersionHistoryManager::load_and_record(&path, "second").unwrap();
    assert_eq!(next.data.old_version.as_deref(), Some("first"));
    assert_eq!(
        VersionHistoryManager::load_and_record(&path, "second").unwrap(),
        next
    );
    let value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"oldVersion": "first", "currentVersion": "second"})
    );
    assert_eq!(
        PaperVersionFetcher::version_message(UpdateDistance::Latest, Some(&next.data)),
        "You are running the latest version\nPrevious version: first"
    );
}

struct VersionResponses(BTreeMap<String, Result<serde_json::Value, FetchError>>);

impl VersionTransport for VersionResponses {
    fn get_json(
        &mut self,
        url: &str,
        user_agent: &str,
        timeout: Duration,
    ) -> Result<serde_json::Value, FetchError> {
        assert_eq!(user_agent, "Paper/26.3 (https://papermc.io)");
        assert_eq!(timeout, Duration::from_secs(5));
        self.0.remove(url).expect(url)
    }
}

#[test]
fn version_fetcher_uses_build_distance_and_handles_unknown_commit() {
    let mut fetcher = PaperVersionFetcher {
        build: BuildInfo {
            brand: "Paper".into(),
            version_simple: "26.3".into(),
            minecraft_version: "26.3".into(),
            build: Some(4),
            git_branch: Some("ver/26.3".into()),
            git_commit: Some("abc".into()),
        },
    };
    let mut transport = VersionResponses(BTreeMap::from([
        (
            "https://fill.papermc.io/v3/projects/paper/versions/26.3/builds".into(),
            Ok(serde_json::json!([{"id": 9}, {"id": 7}])),
        ),
        (
            "https://api.github.com/repos/PaperMC/Paper/compare/ver%2F26.3...abc".into(),
            Err(FetchError::NotFound),
        ),
    ]));
    assert_eq!(VERSION_CACHE_TIME, Duration::from_secs(720));
    assert_eq!(
        fetcher.build_distance(&mut transport),
        UpdateDistance::Behind(5)
    );
    fetcher.build.build = None;
    assert_eq!(
        fetcher.build_distance(&mut transport),
        UpdateDistance::Unknown
    );
    fetcher.build.git_commit = None;
    assert_eq!(
        fetcher.build_distance(&mut transport),
        UpdateDistance::Development
    );
}

#[test]
fn snapshot_inventory_and_live_inventory_mutate_at_different_times() {
    use super::block::ItemStack;
    let mut world = TestWorld::default();
    world.put("minecraft:chest");
    let mut chest: CraftChest = AT.state(&world).unwrap().typed(&world).unwrap();
    let item = || ItemStack {
        item: "minecraft:apple".into(),
        count: 1,
        components: Compound::new(),
    };
    chest
        .edit(&mut world, |data| data.inventory.replace(1, Some(item())))
        .unwrap()
        .unwrap();
    assert!(chest.inventory(&world).unwrap().slot(1).unwrap().is_none());
    chest
        .edit_inventory(&mut world, |live| live.replace(2, Some(item())))
        .unwrap()
        .unwrap();
    assert!(
        chest
            .snapshot_inventory(&world)
            .unwrap()
            .slot(2)
            .unwrap()
            .is_none()
    );
    assert!(chest.update(&mut world, false, false));
    assert!(chest.inventory(&world).unwrap().slot(1).unwrap().is_some());
    assert!(chest.inventory(&world).unwrap().slot(2).unwrap().is_none());
    assert_eq!(world.changes, 2);
}

#[test]
fn proxy_forwarding_verifies_signature_before_decoding() {
    use super::proxy::{ForwardingError, VelocityProxy};
    use openssl::{hash::MessageDigest, pkey::PKey, sign::Signer};

    let key = PKey::hmac(b"test secret").unwrap();
    let mut signer = Signer::new(MessageDigest::sha256(), &key).unwrap();
    let mut message = vec![1, 9];
    message.extend_from_slice(b"192.0.2.1");
    message.extend_from_slice(&ALICE);
    message.extend_from_slice(b"\x05Alice\x01\x08textures\x03xyz\x00");
    signer.update(&message).unwrap();
    let mut packet = signer.sign_to_vec().unwrap();
    packet.extend_from_slice(&message);
    let (data, trailing) = VelocityProxy::decode(&packet, b"test secret").unwrap();
    assert_eq!(data.address.to_string(), "192.0.2.1");
    assert_eq!(data.profile.id, ALICE);
    assert_eq!(data.profile.properties, [textures("xyz")]);
    assert!(trailing.remaining().is_empty());
    packet[32] ^= 1;
    assert!(matches!(
        VelocityProxy::decode(&packet, b"test secret"),
        Err(ForwardingError::InvalidSignature)
    ));
    assert!(matches!(
        VelocityProxy::decode(&packet[..12], b"test secret"),
        Err(ForwardingError::Truncated)
    ));
}

#[test]
fn mob_goal_keys_handle_native_aliases_and_anonymous_classes() {
    use super::entity::MobGoalHelper;
    assert_eq!(
        MobGoalHelper::goal_key(
            "AbstractSkeleton",
            "AbstractSkeleton",
            true,
            "AbstractSkeleton$1"
        )
        .unwrap()
        .key,
        "minecraft:skeleton_melee"
    );
    assert_eq!(
        MobGoalHelper::goal_key("Bee", "Bee", true, "Bee$PollinateGoal")
            .unwrap()
            .key,
        "minecraft:bee_pollinate"
    );
    assert!(MobGoalHelper::goal_key("Bee", "Bee", true, "Bee$7").is_none());
}

#[test]
fn metrics_reports_only_due_charts_with_paper_payload_keys() {
    use super::server::{ChartValue, Metrics, MetricsChart, MetricsHost};
    let mut metrics = Metrics::new("Paper".into(), "server".into(), 0, 0, 800);
    metrics.add_custom_chart(MetricsChart::new("players", || {
        Some(ChartValue::SingleLine(6))
    }));
    metrics.add_custom_chart(MetricsChart::new("empty", || {
        Some(ChartValue::SingleLine(0))
    }));
    assert_eq!(metrics.take_due(179_999, false), 0);
    assert_eq!(metrics.take_due(180_000, false), 1);
    assert_eq!(metrics.take_due(180_800, false), 1);
    assert_eq!(metrics.take_due(180_800, false), 0);
    let payload = metrics.payload(&MetricsHost {
        os_name: "OS".into(),
        os_arch: "arch".into(),
        os_version: "1".into(),
        cores: 3,
    });
    assert_eq!(payload["serverUUID"], "server");
    assert_eq!(
        payload["plugins"][0]["customCharts"],
        serde_json::json!([{"chartId":"players","data":{"value":6}}])
    );
}

#[test]
fn gui_stats_updates_and_closes_without_a_desktop() {
    use super::server::{GraphColor, GraphData, GuiStatsComponent, PaperServerGui, RAMGraph};
    let mut gui = GuiStatsComponent::default();
    let data = GraphData {
        total: 100,
        free: 20,
        max: 100,
    };
    gui.update(data, 21_500_000, [20.0, 19.6, 21.4]);
    assert_eq!(gui.graph.samples().len(), RAMGraph::SAMPLES);
    assert_eq!(gui.graph.samples().back(), Some(&data));
    assert_eq!(GraphColor::fill(0), [0, 127, 0, 125]);
    assert_eq!(gui.details.lines[2], "Avg tick: 21.500 ms");
    gui.close();
    gui.update(GraphData::default(), 0, [0.0; 3]);
    assert_eq!(gui.graph.samples().back(), Some(&data));
    assert_eq!(
        PaperServerGui::console_line("one\x1b[31m two\x1b[0m"),
        "one two"
    );
}
