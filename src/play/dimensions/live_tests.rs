use super::*;
use crate::player_data::PlayerStore;
use crate::registry::VANILLA_SNAPSHOT;

fn install_garden(world_root: &Path) -> io::Result<()> {
    crate::datapack::tests::write_pack(
        world_root,
        "test",
        None,
        &[
            (
                "test/dimension_type/garden.json",
                r##"{"min_y":-16,"height":32,"logical_height":32,"coordinate_scale":2,"has_skylight":true,"infiniburn":"#minecraft:infiniburn_overworld"}"##,
            ),
            (
                "test/dimension/outer/garden.json",
                r#"{"type":"test:garden","generator":{"type":"minecraft:flat","settings":{"biome":"minecraft:plains","layers":[{"block":"minecraft:bedrock","height":1},{"block":"minecraft:grass_block","height":1}]}}}"#,
            ),
        ],
    )
}

#[test]
fn custom_dimension_mounts_transfers_and_restores_saved_players() -> io::Result<()> {
    const KEY: &str = "test:outer/garden";
    let root = tempfile::tempdir()?;
    let world_root = root.path().join("world");
    std::fs::write(
        root.path().join("bukkit.yml"),
        "settings: {allow-end: false}\n",
    )?;
    std::fs::create_dir(root.path().join("config"))?;
    std::fs::write(
        root.path().join("config/paper-global.yml"),
        "misc: {enable-nether: false}\n",
    )?;
    let properties = ServerProperties::from_bytes(
        b"level-name=world\nlevel-type=minecraft:flat\nlevel-seed=91\nserver-port=0\nserver-ip=127.0.0.1\nonline-mode=false\ngenerate-structures=false\ninitial-enabled-packs=vanilla,file/test\n",
    )?;
    install_garden(&world_root)?;
    let registry = Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?);
    let start = || {
        LocalServer::with_properties(
            DedicatedWorld::resolve(root.path(), &properties)?,
            registry.clone(),
            PlaySettings::default(),
        )
    };
    let server = start()?;
    assert!(server.dimension_keys().any(|key| key == KEY));
    let custom = &server.worlds.get_by_key(KEY).unwrap().world;
    assert_eq!(custom.dimension_type_key(), "test:garden");
    assert_eq!(custom.build_range(), -16..16);
    assert_eq!(custom.access().dimension_key().as_deref(), Some(KEY));
    assert_ne!(custom.access().uid(), server.world_access().uid());
    assert_eq!(custom.player_spawn(&registry)?.pos, [8.5, -14., 8.5]);

    let (view, _) = custom.watch(ChunkPos::new(0, 0))?;
    assert_eq!(
        view.block([8, -15, 8]).unwrap().name().to_string_lossy(),
        "minecraft:grass_block"
    );
    custom.set_block(
        &view,
        [8, -15, 8],
        crate::chunk::BlockState::new("minecraft:stone"),
    )?;
    custom.save_chunks()?;
    drop(view);

    let profile = crate::protocol::Profile::offline("GardenVisitor")?;
    game::transfer_to_custom_for_test(
        &server,
        &crate::protocol::online::AuthenticatedProfile {
            id: profile.id,
            name: profile.name.clone(),
            properties: Vec::new(),
        },
        KEY,
    )?;
    server.shutdown()?;

    let server = start()?;
    let saved = PlayerStore::open_disposable(&world_root)?
        .load(profile.id)?
        .unwrap();
    let restored = server.worlds.for_player(Some(&saved))?.unwrap();
    assert_eq!(restored.world.dimension_key(), KEY);
    assert_eq!(restored.directory, dimension_storage_dir(&world_root, KEY)?);
    let (view, _) = restored.world.watch(ChunkPos::new(0, 0))?;
    assert_eq!(
        view.block([8, -15, 8]).unwrap().name().to_string_lossy(),
        "minecraft:stone"
    );
    drop(view);
    server.shutdown()
}

#[cfg(target_os = "linux")]
#[test]
fn custom_dimension_mounts_under_the_primary_java_session() -> io::Result<()> {
    use crate::level::{LevelMetadata, SessionLock};
    use crate::nbt::{self, Tag};

    let root = tempfile::tempdir()?;
    let world = root.path().join("world");
    install_garden(&world)?;
    std::fs::write(
        root.path().join("bukkit.yml"),
        "settings: {allow-end: false}\n",
    )?;
    let mut fields = nbt::snbt::compound(
        r#"{version:19133,DataPacks:{Enabled:["vanilla","file/test"]},WorldGenSettings:{
            seed:91L,generate_features:0b,dimensions:{
                overworld:{type:overworld,generator:{type:flat,settings:{
                    biome:plains,layers:[{height:1,block:bedrock}]
                }}}
            }
        }}"#,
    )?;
    fields.insert("DataVersion", Tag::Int(crate::chunk::DATA_VERSION));
    fields.insert(
        "Version",
        Tag::Compound(
            [("Id", Tag::Int(crate::chunk::DATA_VERSION))]
                .into_iter()
                .collect(),
        ),
    );
    LevelMetadata::from_nbt([("Data", Tag::Compound(fields))].into_iter().collect())?
        .write_new(world.join("level.dat"))?;
    let props = ServerProperties::from_bytes(b"level-name=world\nserver-port=0\nserver-ip=127.0.0.1\nonline-mode=false\ngenerate-structures=false\n")?;
    let server = LocalServer::with_properties(
        DedicatedWorld::resolve(root.path(), &props)?,
        Arc::new(RegistrySnapshot::load(VANILLA_SNAPSHOT)?),
        PlaySettings::default(),
    )?;
    let level = server.worlds.get_by_key("test:outer/garden").unwrap();
    assert!(level.world.in_place_java());
    assert!(SessionLock::is_locked(&world)?);
    assert_eq!(level.world.seed(), Some(91));
    assert!(!level.directory.join("session.lock").exists());
    let (view, _) = level.world.watch(ChunkPos::new(0, 0))?;
    assert_eq!(
        view.block([8, -15, 8]).unwrap().name().to_string_lossy(),
        "minecraft:grass_block"
    );
    drop(view);
    server.shutdown()?;
    assert!(!SessionLock::is_locked(&world)?);
    Ok(())
}
