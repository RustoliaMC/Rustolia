// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use crate::{play::LocalServer, registry::RegistrySnapshot};
use std::sync::mpsc;

fn registry() -> io::Result<RegistrySnapshot> {
    RegistrySnapshot::load(crate::assets_path::resolve(
        crate::registry::VANILLA_SNAPSHOT,
    ))
}

fn backend(server: &LocalServer) -> io::Result<Backend> {
    let access = server.world_access();
    let store = Arc::new(OnceLock::new());
    assert!(store.set(Weak::new()).is_ok());
    Ok(Backend {
        name: "owner-test".into(),
        live: Arc::new(LiveServer {
            players: server.player_entities(),
            snapshots: Arc::new(Vec::new),
            worlds: vec![LiveWorld {
                name: "world".into(),
                access,
                rules: server.game_rule_access(),
                border: Box::new(|_| None),
            }],
            operators: None,
            registry: registry()?,
            manager: OnceLock::new(),
        }),
        metadata: Arc::default(),
        pool: Arc::default(),
        store,
        registrations: Arc::default(),
        enabled: Arc::new(AtomicBool::new(true)),
        next_task: 0,
        tasks: BTreeMap::new(),
        visible_player: None,
        terrain_event: false,
    })
}

#[test]
#[ignore = "requires the vanilla registry snapshot"]
fn live_block_and_entity_imports_respect_the_region_owner() -> io::Result<()> {
    use abi::{entity::Host as _, world::Host as _};

    let root = tempfile::tempdir()?;
    let server = LocalServer::start(root.path(), 0, Arc::new(registry()?))?;
    let mut backend = backend(&server)?;
    let access = server.world_access();
    let id = LiveServer::world_id(&access);
    let chunk = access.world_spawn().expect("world spawn").pos;
    let [x, z] = [chunk[0].floor() as i32, chunk[2].floor() as i32];
    let pos = [x, 70, z];
    let chunk = ChunkPos::new(x >> 4, z >> 4);
    let stone =
        move || live_imports::block_state(pos, &crate::chunk::BlockState::new("minecraft:stone"));
    assert!(matches!(
        backend.get_block(id, stone().pos),
        Err(Error::WrongRegion)
    ));
    assert!(matches!(
        backend.set_block(id, stone(), false),
        Err(Error::WrongRegion)
    ));
    let at = [f64::from(x) + 0.25, 72., f64::from(z) + 0.25];
    let pig = || NamespacedKey {
        namespace: "minecraft".into(),
        key: "pig".into(),
    };
    assert!(matches!(
        backend.spawn_entity(id, live_imports::vector(at), pig()),
        Err(Error::WrongRegion)
    ));

    let (send, recv) = mpsc::channel();
    access.load_chunk_async(chunk, true, true, move |loaded| {
        let mut run = || -> Result<Uuid, Error> {
            assert!(loaded);
            backend.set_block(id, stone(), false)?;
            let block = backend.get_block(id, stone().pos)?;
            assert_eq!(block.material.key, "stone");

            let entity = backend.spawn_entity(id, live_imports::vector(at), pig())?;
            backend.set_custom_name(entity, Some(plain("Owner test".into())))?;
            assert_eq!(
                backend.inspect(entity)?.custom_name.map(text).as_deref(),
                Some("Owner test")
            );
            let pdc = backend.inspect(entity)?.pdc;
            let key = || NamespacedKey {
                namespace: "test".into(),
                key: "owner".into(),
            };
            abi::pdc::Host::set(&mut backend, pdc, key(), abi::pdc::Value::Int(12))?;
            assert!(matches!(
                abi::pdc::Host::get(&mut backend, pdc, key())?,
                Some(abi::pdc::Value::Int(12))
            ));

            let item = abi::item::ItemStack {
                material: NamespacedKey {
                    namespace: "minecraft".into(),
                    key: "stone".into(),
                },
                count: 3,
                display_name: Some(plain("Dropped stone".into())),
                lore: vec![plain("Live stack".into())],
                custom_model_data: Some(123),
                enchantments: Vec::new(),
                pdc: vec![(key(), abi::pdc::Value::Int(12))],
            };
            let dropped = backend.drop_item(id, live_imports::vector(at), item)?;
            let item_id = backend.inspect(dropped)?.id;
            let item = backend
                .live
                .world(id)?
                .access
                .plugin_entities(item_id)
                .into_iter()
                .find_map(|view| view.item)
                .ok_or(Error::Retired)?;
            assert_eq!(item.count, 3);
            assert_eq!(item.custom_name().as_deref(), Some("Dropped stone"));
            assert!(
                item.components()
                    .get("minecraft:custom_model_data")
                    .is_some()
            );
            assert!(item.components().get("minecraft:custom_data").is_some());

            let target = Location {
                world: id,
                position: live_imports::vector([at[0], at[1] + 1., at[2]]),
                yaw: 90.,
                pitch: 0.,
            };
            backend.teleport_async(entity, target, 7)?;
            assert_eq!(backend.inspect(entity)?.position.position.y, at[1] + 1.);
            assert_eq!(backend.inspect(entity)?.position.yaw, 90.);
            Ok(entity)
        };
        let result = run();
        let _ = send.send((backend, result));
    })?;
    let (mut backend, result) = recv
        .recv_timeout(Duration::from_secs(12))
        .map_err(io::Error::other)?;
    let entity = result.map_err(|error| io::Error::other(format!("{error:?}")))?;
    assert!(matches!(backend.remove(entity), Err(Error::WrongRegion)));
    let (send, recv) = mpsc::channel();
    access.load_chunk_async(chunk, false, true, move |loaded| {
        assert!(loaded);
        let result = backend.remove(entity);
        let gone = matches!(backend.inspect(entity), Err(Error::Retired));
        backend.shutdown();
        backend.pool.close();
        let _ = send.send((result, gone));
    })?;
    let (removed, gone) = recv
        .recv_timeout(Duration::from_secs(12))
        .map_err(io::Error::other)?;
    assert!(removed.is_ok(), "{removed:?}");
    assert!(gone);
    server.shutdown()
}

#[test]
fn cancellation_and_shutdown_retire_reserved_and_queued_work() {
    let pool = AsyncPool::default();
    let (send, recv) = mpsc::channel();
    let cancelled = pool.reserve_completion().unwrap();
    pool.cancel_completion(cancelled);
    let unexpected = send.clone();
    pool.complete(
        cancelled,
        Box::new(move || unexpected.send("cancelled").unwrap()),
    );
    let finished = pool.reserve_completion().unwrap();
    let done = send.clone();
    pool.complete(finished, Box::new(move || done.send("finished").unwrap()));
    assert_eq!(
        recv.recv_timeout(Duration::from_secs(2)).unwrap(),
        "finished"
    );
    let duplicate = send.clone();
    pool.complete(
        finished,
        Box::new(move || duplicate.send("duplicate").unwrap()),
    );

    let queued = pool
        .submit(
            Duration::from_secs(3600),
            Box::new(move || send.send("shutdown").unwrap()),
        )
        .unwrap();
    let abandoned = pool.reserve_completion().unwrap();
    let state = pool.queue.0.lock().unwrap();
    assert!(state.jobs.contains_key(&queued));
    assert!(state.reserved.contains(&abandoned));
    drop(state);
    pool.close();
    let state = pool.queue.0.lock().unwrap();
    assert!(state.jobs.is_empty() && state.reserved.is_empty());
    assert!(recv.try_recv().is_err());
}
