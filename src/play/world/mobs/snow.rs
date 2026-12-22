//! Block.pushEntitiesUp for an increase in block collision height.
use super::{Arc, ChunkData, ChunkPos, HashMap, Simulation, ground};
use crate::play::roster::snow_top;
use crate::registry::CollisionBox;

impl Simulation {
    pub(in crate::play::world) fn raise_snow(
        &self,
        ground: &ground::Ground,
        terrain: &HashMap<ChunkPos, Arc<ChunkData>>,
        pos: [i32; 3],
        layers: u8,
    ) {
        self.push_entities_up(
            ground,
            pos,
            |key| terrain.contains_key(&key),
            |body| snow_top(pos, layers, body),
        );
    }

    pub(in crate::play::world) fn push_entities_up(
        &self,
        ground: &ground::Ground,
        [x, _, z]: [i32; 3],
        available: impl Fn(ChunkPos) -> bool,
        height_at: impl Fn(CollisionBox) -> Option<f64>,
    ) {
        // Items, vehicles and stands can overlap from an adjacent chunk.
        let cells = ((z - 1) >> 4..=(z + 1) >> 4)
            .flat_map(move |cz| ((x - 1) >> 4..=(x + 1) >> 4).map(move |cx| ChunkPos::new(cx, cz)))
            .filter(|key| available(*key));
        // A paired checkpoint must see either both moves or neither. Release
        // the ground lock before taking the mob snapshot lock.
        let _publication = self.rewards.read().unwrap();
        ground.push_entities_up(cells.clone(), &height_at);
        let mut boats = self.boats.lock().unwrap();
        for cell in cells.clone() {
            for boat in boats.get_mut(&cell).into_iter().flatten() {
                if let Some(height) = height_at(boat.body()) {
                    boat.pose.pos[1] = height;
                }
            }
        }
        drop(boats);
        let mut stands = self.stands.lock().unwrap();
        for cell in cells.clone() {
            for stand in stands.get_mut(&cell).into_iter().flatten() {
                if !stand.appearance.marker()
                    && let Some(height) = height_at(stand.body())
                {
                    stand.pose.pos[1] = height;
                }
            }
        }
        drop(stands);
        let mut state = self.state.lock().unwrap();
        for (&cell, group) in &mut state.by_chunk {
            // Mob dimensions can extend past the neighboring chunks,
            // including when a plugin changes the scale attribute.
            if !available(cell) {
                continue;
            }
            for index in 0..group.len() {
                let mob = &group[index];
                if let Some(height) = height_at(mob.body(mob.pose.pos)) {
                    let mob = &mut Arc::make_mut(group)[index];
                    mob.pose.pos[1] = height;
                    // Entity.snapTo updates the head rotation but retains velocity.
                    mob.brain.head_yaw = mob.pose.rotation[0];
                }
            }
        }
    }
}

#[test]
#[ignore = "requires the Canvas registry snapshot"]
fn farming_raises_entities_on_covered_paths_and_trampled_farmland() -> std::io::Result<()> {
    use super::{EntityPose, Kind, Mob, boats, farming};
    use crate::chunk::BlockState;
    use crate::play::{CENTER, PlaySettings, Roster, World, time};
    use crate::player_data::Item;

    let dir = tempfile::tempdir()?;
    let registry = Arc::new(crate::registry::RegistrySnapshot::load(
        crate::registry::VANILLA_SNAPSHOT,
    )?);
    let settings = PlaySettings::default();
    let (mut world, executor) = World::open(dir.path(), settings.rate)?;
    world.registry = Some(registry.clone());
    world.install_ground(
        dir.path(),
        registry.clone(),
        Default::default(),
        Default::default(),
    )?;
    world.time = Some(time::Time::start(dir.path(), &registry, &world, None)?);
    let roster = Roster::default();
    world.install_mobs(dir.path(), registry, roster.entities(), &settings, false)?;
    let (view, _) = world.watch(CENTER)?;
    world
        .live
        .control(CENTER)
        .unwrap()
        .post(crate::tick::Action::Pause)
        .unwrap();
    world.call(CENTER, |_| ())?;
    world.call(CENTER, |_| ())?;

    for (x, soil) in [
        (40, BlockState::new("minecraft:dirt_path")),
        (
            44,
            BlockState::new("minecraft:farmland").with_property("moisture", "7"),
        ),
    ] {
        let pos = [x, 64, 40];
        let on_soil = [f64::from(x) + 0.5, 64.9375, 40.5];
        let outside = [f64::from(x) + 1.75, 64.9375, 40.5];
        let motion = [0.02, -0.01, 0.];
        assert!(world.set_block(&view, pos, soil.clone())?);
        world.drop_stacks(
            &view,
            None,
            ground::Source::Plugin(on_soil, false),
            vec![Item::new("stone", 1)?],
        )?;
        if x == 40 {
            assert!(world.set_block(&view, [x, 65, 40], BlockState::new("minecraft:stone"))?);
        }
        let sim = world.mobs.clone();
        let ground = world.ground.clone();
        let live = world.live.clone();
        world.call(CENTER, move |chunks| -> std::io::Result<()> {
            let sim = sim.get().unwrap();
            let ground = ground.get().unwrap();
            let pose = |pos| EntityPose {
                pos,
                motion,
                ..Default::default()
            };
            {
                let mut state = sim.state.lock().unwrap();
                state.insert(Mob::new(x, Kind::Pig, pose(on_soil), true)?);
                state.insert(Mob::new(x + 1, Kind::Pig, pose(outside), true)?);
            }
            sim.boats
                .lock()
                .unwrap()
                .entry(CENTER)
                .or_default()
                .push(boats::Boat::new(
                    x + 100,
                    [x as u8; 16],
                    "minecraft:minecart",
                    pose(on_soil),
                ));
            if x == 40 {
                // At most four of the nine ticking columns activate per pass.
                // The center may be last in the iteration order.
                for _ in 0..3 {
                    farming::tick(sim, chunks, &live, ground, None, &mut None)?;
                    if chunks.farm_active.contains(&CENTER) {
                        break;
                    }
                }
            } else {
                let actor = {
                    let state = sim.state.lock().unwrap();
                    let mob = state.by_chunk[&CENTER]
                        .iter()
                        .find(|mob| mob.id == x)
                        .unwrap();
                    farming::trample::Actor::Mob(mob.id, mob.contact_actor())
                };
                assert!(farming::trample_soil(
                    sim, chunks, ground, pos, &soil, actor
                )?);
            }
            {
                let state = sim.state.lock().unwrap();
                let mobs = &state.by_chunk[&CENTER];
                let raised = mobs.iter().find(|m| m.id == x).unwrap();
                assert_eq!(raised.pose.pos[1], 65.);
                assert_eq!(raised.pose.motion, motion);
                assert_eq!(
                    mobs.iter().find(|m| m.id == x + 1).unwrap().pose.pos,
                    outside
                );
            }
            let vehicles = sim.boats.lock().unwrap();
            let cart = vehicles[&CENTER].iter().find(|b| b.id == x + 100).unwrap();
            assert_eq!(cart.pose.pos[1], 65.);
            assert_eq!(cart.pose.motion, motion);
            Ok(())
        })??;
        assert_eq!(view.block(pos), Some(BlockState::new("minecraft:dirt")));
        assert!(
            world
                .drops(CENTER, 0)
                .items
                .values()
                .any(|item| { item.pos() == [on_soil[0], 65., on_soil[2]] })
        );
    }
    drop(view);
    executor.shutdown().unwrap();
    Ok(())
}
