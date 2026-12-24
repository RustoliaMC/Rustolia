// SPDX-License-Identifier: GPL-3.0-only
//! Exercise the public plugin facades independently of either live host.
use super::*;
use permissions::{Permissible, PermissibleBase, PermissionAttachment};
use player::Player;
use scheduler::Owner;
use std::sync::Mutex;

const PLAYER: Uuid = (3, 4);
const WORLD: Uuid = (5, 6);
const OTHER: Uuid = (7, 8);
#[derive(Default)]
struct Bridge {
    jobs: Mutex<Vec<(Owner, Task, Option<Task>)>>,
    messages: Mutex<Vec<Uuid>>,
    subject: Arc<Mutex<PermissibleBase>>,
    stations: Mutex<Vec<Workstation>>,
    limits: Mutex<Vec<(SpawnCategory, i32)>>,
}
impl HostBridge for Bridge {
    fn schedule(&self, req: Schedule, run: Task, retired: Option<Task>) -> Result<TaskHandle> {
        let mut jobs = self.jobs.lock().unwrap();
        jobs.push((req.owner, run, retired));
        Ok(TaskHandle::for_owner(jobs.len() as u64, req.owner, || {
            false
        }))
    }
    fn register_command(&self, _: CommandBuilder) -> Result {
        unreachable!()
    }
    fn register_events(&self, _: EventRegistry) -> Result {
        unreachable!()
    }
    fn log(&self, _: &str) {}
    fn broadcast(&self, _: Component) {
        unreachable!()
    }
    fn send_message(&self, id: Uuid, _: Component) -> Result {
        self.messages.lock().unwrap().push(id);
        Ok(())
    }
    fn online_players(&self) -> Result<Vec<Uuid>> {
        Ok(vec![PLAYER, OTHER])
    }
    fn player_permissions(&self, id: Uuid) -> Result<Arc<Mutex<PermissibleBase>>> {
        assert_eq!(id, PLAYER);
        Ok(self.subject.clone())
    }
    fn has_permission(&self, id: Uuid, node: &str) -> bool {
        id == PLAYER && self.subject.lock().unwrap().has_permission(node)
    }
    fn get_block(&self, _: Uuid, _: BlockPos) -> Result<BlockState> {
        unreachable!()
    }
    fn player_data(&self, _: Uuid, _: &NamespacedKey) -> Result<Option<pdc::Value>> {
        unreachable!()
    }
    fn set_player_data(&self, _: Uuid, _: &NamespacedKey, _: pdc::Value) -> Result {
        unreachable!()
    }
    fn open_workstation(
        &self,
        id: Uuid,
        kind: Workstation,
        at: Option<Location>,
        force: bool,
    ) -> Result<Option<u64>> {
        assert_eq!(id, PLAYER);
        assert_eq!(at, Some(player().location));
        assert!(force);
        let mut stations = self.stations.lock().unwrap();
        stations.push(kind);
        Ok(Some(stations.len() as u64))
    }
    fn sent_chunks(&self, id: Uuid) -> Result<Vec<(i32, i32)>> {
        assert_eq!(id, PLAYER);
        Ok(vec![(-1, 5), (5, 4)])
    }
    fn set_spawn_limit(&self, id: Uuid, category: SpawnCategory, value: i32) -> Result {
        assert_eq!(id, WORLD);
        self.limits.lock().unwrap().push((category, value));
        Ok(())
    }
    fn spawn_limit(&self, id: Uuid, category: SpawnCategory) -> Result<i32> {
        assert_eq!(id, WORLD);
        self.limits
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(k, _)| *k == category)
            .map(|(_, v)| *v)
            .ok_or("unknown category".into())
    }
}
fn player() -> Player {
    Player {
        id: PLAYER,
        name: "Alex".into(),
        location: Location {
            world: WORLD,
            x: -0.5,
            y: 70.,
            z: 81.,
            yaw: 0.,
            pitch: 0.,
        },
    }
}
#[test]
fn attachment_changes_are_visible_to_filtered_broadcasts() -> Result {
    let host = Arc::new(Bridge::default());
    let ctx = PluginContext(host.clone());
    let player = player();
    let mut permission = PermissionAttachment::new("chat");
    permission.set_permission("chat.*", true);
    let id = player.add_attachment(&ctx, permission)?;
    assert!(player.is_permission_set(&ctx, "chat.news")?);
    assert!(player.has_permission(&ctx, "chat.news"));
    let message = Component::text("news");
    assert_eq!(
        ctx.server()
            .broadcast_permission(message.clone(), "chat.news")?,
        1
    );
    assert!(player.remove_attachment(&ctx, id)?);
    assert!(!player.remove_attachment(&ctx, id)?);
    player.recalculate_permissions(&ctx)?;
    assert!(player.effective_permissions(&ctx)?.is_empty());
    assert_eq!(
        ctx.server()
            .broadcast_permission(message.clone(), "chat.news")?,
        0
    );
    assert_eq!(
        ctx.server().broadcast_filtered(message, |id| id == OTHER)?,
        1
    );
    assert_eq!(*host.messages.lock().unwrap(), [PLAYER, OTHER]);
    Ok(())
}
#[test]
fn workstation_methods_preserve_the_requested_station_and_location() -> Result {
    let host = Arc::new(Bridge::default());
    let ctx = PluginContext(host.clone());
    let p = player();
    for (i, open) in [
        Player::open_workbench,
        Player::open_anvil,
        Player::open_enchanting,
        Player::open_grindstone,
        Player::open_loom,
        Player::open_cartography_table,
        Player::open_smithing_table,
        Player::open_stonecutter,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(open(&p, &ctx, Some(p.location), true)?, Some(i as u64 + 1));
    }
    use Workstation::*;
    assert_eq!(
        *host.stations.lock().unwrap(),
        [
            Workbench,
            Anvil,
            Enchanting,
            Grindstone,
            Loom,
            CartographyTable,
            SmithingTable,
            Stonecutter
        ]
    );
    let (x, z) = p.location.chunk();
    assert!(p.is_chunk_sent(&ctx, x, z)?);
    assert!(!p.is_chunk_sent(&ctx, z, x)?);
    Ok(())
}
#[test]
fn category_methods_use_distinct_world_limits() -> Result {
    let host = Arc::new(Bridge::default());
    let ctx = PluginContext(host.clone());
    let w = ctx.world(WORLD);
    w.set_monster_spawn_limit(1)?;
    w.set_animal_spawn_limit(2)?;
    w.set_water_animal_spawn_limit(3)?;
    w.set_water_ambient_spawn_limit(4)?;
    w.set_water_underground_creature_spawn_limit(5)?;
    w.set_ambient_spawn_limit(6)?;
    w.set_axolotl_spawn_limit(7)?;
    assert_eq!(
        [
            w.monster_spawn_limit()?,
            w.animal_spawn_limit()?,
            w.water_animal_spawn_limit()?,
            w.water_ambient_spawn_limit()?,
            w.water_underground_creature_spawn_limit()?,
            w.ambient_spawn_limit()?,
            w.axolotl_spawn_limit()?
        ],
        [1, 2, 3, 4, 5, 6, 7]
    );
    assert_eq!(
        host.limits
            .lock()
            .unwrap()
            .iter()
            .map(|(c, _)| c.name())
            .collect::<Vec<_>>(),
        [
            "monster",
            "animal",
            "water_animal",
            "water_ambient",
            "water_underground_creature",
            "ambient",
            "axolotl"
        ]
    );
    Ok(())
}
#[test]
fn entity_lock_is_taken_only_on_execution() -> Result {
    let host = Arc::new(Bridge::default());
    let ctx = PluginContext(host.clone());
    let lock = Arc::new(Mutex::new(3));
    let held = lock.lock().unwrap();
    let task = player()
        .scheduler(&ctx)
        .run_with_lock(lock.clone(), |v| *v += 1, None)?;
    assert!(task.is_sync());
    let (owner, job, _) = host.jobs.lock().unwrap().pop().unwrap();
    assert_eq!(owner, Owner::Entity(PLAYER));
    assert_eq!(*held, 3);
    drop(held);
    job();
    assert_eq!(*lock.lock().unwrap(), 4);
    Ok(())
}

#[test]
fn wasm_bridge_overrides_generated_operations() {
    let source = include_str!("wasm.rs");
    let bridge = source
        .split_once("impl HostBridge for Bridge {")
        .unwrap()
        .1
        .split("\n}")
        .next()
        .unwrap();
    let overrides: std::collections::BTreeSet<_> = bridge
        .lines()
        .filter_map(|line| line.trim().strip_prefix("fn ")?.split_once('('))
        .map(|(name, _)| name)
        .collect();
    macro_rules! missing_overrides {
        ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)*) => {
            [$(stringify!($name)),*].into_iter().filter(|name| !overrides.contains(name))
        };
    }
    let missing: Vec<_> = host_methods!(missing_overrides).collect();
    assert!(missing.is_empty(), "missing WASM forwards: {missing:?}");
}
